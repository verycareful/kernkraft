// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The XML of a part, as a tree that keeps how it was written. What nobody
//! edited is written back from the source's own characters: quotes, spacing,
//! line ends, comments, CDATA and processing instructions. An edit changes
//! its own bytes, and a node that moves takes its namespaces with it.

mod edit;
mod read;
mod table;
mod write;

use std::sync::{Arc, LazyLock};

use crate::{Limits, OpcError};

/// The namespace the `xml` prefix is bound to without a declaration.
const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
/// Markup compatibility (ECMA-376 Part 3): its attributes name prefixes in
/// their values.
const MC_NAMESPACE: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// An element of one [`XmlDoc`]. An id belongs to the document that gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(usize);

/// The name of an element or attribute. A namespace and a local name say what
/// it is; the prefix is how it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name<'a> {
    pub namespace: Option<&'a str>,
    pub prefix: &'a str,
    pub local: &'a str,
}

#[derive(Clone, Copy, Debug)]
enum Encoding {
    Utf8 { marked: bool },
    Utf16Le,
    Utf16Be,
}

/// An XML document. Only elements have ids; the text, comments and processing
/// instructions between them stay with the element that holds them.
#[derive(Clone, Debug)]
pub struct XmlDoc {
    encoding: Encoding,
    /// What stands before the root element, and after it.
    prolog: String,
    epilog: String,
    elements: table::Table,
    root: NodeId,
}

#[derive(Clone, Debug, Default)]
struct Element {
    parent: Option<NodeId>,
    namespace: Option<String>,
    prefix: String,
    local: String,
    /// Namespace declarations too, in the order they are written.
    attributes: Vec<Attribute>,
    /// The space before `>` or `/>`.
    tail: String,
    content: Vec<Content>,
    /// The end tag as written; `None` for an element written `<a/>`.
    end_tag: Option<String>,
}

impl Element {
    /// The bytes the element and what it holds beside elements take.
    fn bytes(&self) -> usize {
        let attributes: usize = self
            .attributes
            .iter()
            .map(|a| std::mem::size_of::<Attribute>() + a.raw.len() + a.value.len())
            .sum();
        let content: usize = self
            .content
            .iter()
            .map(|c| {
                std::mem::size_of::<Content>()
                    + match c {
                        Content::Element(_) => 0,
                        Content::Other { raw, .. } => 2 * raw.len(),
                    }
            })
            .sum();
        std::mem::size_of::<Element>() + attributes + content
    }
}

#[derive(Clone, Debug)]
struct Attribute {
    /// The space before the name.
    lead: String,
    prefix: String,
    local: String,
    /// `=` with the spaces around it.
    equals: String,
    quote: char,
    /// The value as written, without its quotes.
    raw: String,
    value: String,
    namespace: Option<String>,
    /// The prefixes a markup compatibility attribute names in its value, with
    /// the namespace each stands for.
    named: Vec<(String, String)>,
}

impl Attribute {
    /// The prefix this declares a namespace for (empty for the default one),
    /// when it is a namespace declaration.
    fn declares(&self) -> Option<&str> {
        match (self.prefix.as_str(), self.local.as_str()) {
            ("", "xmlns") => Some(""),
            ("xmlns", local) => Some(local),
            _ => None,
        }
    }

    fn matches(&self, namespace: Option<&str>, local: &str) -> bool {
        self.declares().is_none() && self.local == local && self.namespace.as_deref() == namespace
    }
}

#[derive(Clone, Debug)]
enum Content {
    Element(NodeId),
    /// Characters, a CDATA section, a comment or a processing instruction.
    Other {
        raw: String,
        /// The characters it stands for; `None` for what is not text.
        chars: Option<String>,
    },
}

impl XmlDoc {
    /// Reads a UTF-8 or UTF-16 document (ECMA-376 Part 2 section 6.2.5). A
    /// document type declaration is refused, so no entity can be declared.
    pub fn parse(bytes: Arc<[u8]>, limits: &Limits) -> Result<Self, OpcError> {
        read::document(&bytes, limits)
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    /// The document in the encoding it was read in.
    pub fn to_bytes(&self) -> Vec<u8> {
        write::document(self)
    }

    fn element(&self, node: NodeId) -> &Element {
        &self.elements[node.0]
    }

    /// Copies the element first where a clone of the document shares it.
    fn element_mut(&mut self, node: NodeId) -> &mut Element {
        &mut self.elements[node.0]
    }

    /// The bytes this document holds that `other`, a clone of it or the one
    /// it was cloned from, does not share: what either edited or added.
    pub fn bytes_beyond(&self, other: &XmlDoc) -> usize {
        self.elements.bytes_beyond(&other.elements)
    }

    /// Lets go of the elements that are no longer in the document. Their ids
    /// name nothing from here on.
    pub fn sweep(&mut self) {
        static GONE: LazyLock<Arc<Element>> = LazyLock::new(Arc::default);
        let mut held = vec![false; self.elements.len()];
        let mut left = vec![self.root];
        while let Some(node) = left.pop() {
            held[node.0] = true;
            left.extend(self.children(node));
        }
        for (at, held) in held.into_iter().enumerate() {
            if !held && !Arc::ptr_eq(self.elements.shared(at), &GONE) {
                self.elements.set(at, GONE.clone());
            }
        }
    }

    pub fn name(&self, node: NodeId) -> Name<'_> {
        let element = self.element(node);
        Name {
            namespace: element.namespace.as_deref(),
            prefix: &element.prefix,
            local: &element.local,
        }
    }

    /// The value of an attribute that is not a namespace declaration.
    pub fn attr(&self, node: NodeId, namespace: Option<&str>, local: &str) -> Option<&str> {
        self.element(node)
            .attributes
            .iter()
            .find(|a| a.matches(namespace, local))
            .map(|a| a.value.as_str())
    }

    /// The elements inside `node`, in order.
    pub fn children(&self, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.element(node).content.iter().filter_map(|c| match c {
            Content::Element(id) => Some(*id),
            Content::Other { .. } => None,
        })
    }

    /// The characters directly inside `node`, CDATA included.
    pub fn text(&self, node: NodeId) -> String {
        self.element(node)
            .content
            .iter()
            .filter_map(|c| match c {
                Content::Other { chars, .. } => chars.as_deref(),
                Content::Element(_) => None,
            })
            .collect()
    }

    /// The namespace `prefix` stands for at `node`, where it is bound: for a
    /// value that names prefixes, as `mc:Choice` does.
    pub fn namespace_of(&self, node: NodeId, prefix: &str) -> Option<&str> {
        self.bound(node, prefix)
    }

    /// The namespace `prefix` stands for at `node`, where it is bound.
    fn bound(&self, node: NodeId, prefix: &str) -> Option<&str> {
        if prefix == "xml" {
            return Some(XML_NAMESPACE);
        }
        let mut at = Some(node);
        while let Some(id) = at {
            let element = self.element(id);
            if let Some(declaration) = element
                .attributes
                .iter()
                .find(|a| a.declares() == Some(prefix))
            {
                // An empty value takes the default namespace away.
                return Some(declaration.value.as_str()).filter(|v| !v.is_empty());
            }
            at = element.parent;
        }
        None
    }

    /// The prefixes `value` names, when it is the value of a markup
    /// compatibility attribute of `node`.
    fn named_prefixes(
        &self,
        node: NodeId,
        namespace: Option<&str>,
        local: &str,
        value: &str,
    ) -> Vec<(String, String)> {
        const LISTS: [&str; 5] = [
            "Ignorable",
            "MustUnderstand",
            "ProcessContent",
            "PreserveElements",
            "PreserveAttributes",
        ];
        let list = namespace == Some(MC_NAMESPACE) && LISTS.contains(&local);
        let requires = namespace.is_none()
            && local == "Requires"
            && self.element(node).namespace.as_deref() == Some(MC_NAMESPACE);
        if !list && !requires {
            return Vec::new();
        }
        value
            .split_whitespace()
            .filter_map(|token| {
                let prefix = token.split(':').next()?;
                Some((prefix.to_owned(), self.bound(node, prefix)?.to_owned()))
            })
            .collect()
    }
}
