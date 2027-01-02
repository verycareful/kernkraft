// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing the tree. A change that would leave the document ill formed is
//! refused before anything moves.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::write::{escape_text, escape_value};
use super::{Attribute, Content, Element, Name, NodeId, XmlDoc};
use crate::OpcError;

fn refused(why: &'static str) -> OpcError {
    OpcError::InvalidEdit { why }
}

/// The characters XML 1.0 can carry (its `Char` production).
fn check_characters(text: &str) -> Result<(), OpcError> {
    let carried = |c| matches!(c, '\t' | '\n' | '\r' | ' '..='\u{FFFD}' | '\u{10000}'..);
    if text.chars().all(carried) {
        Ok(())
    } else {
        Err(refused("XML cannot carry one of the characters"))
    }
}

/// A name without a colon, as XML namespaces has prefixes and local names.
fn check_name(name: &str) -> Result<(), OpcError> {
    let mut chars = name.chars();
    let first = chars.next().is_some_and(|c| c.is_alphabetic() || c == '_');
    if first && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        Ok(())
    } else {
        Err(refused("not an XML name"))
    }
}

/// What every name has to be, and every name of an edit.
fn check(name: Name<'_>) -> Result<(), OpcError> {
    check_name(name.local)?;
    if !name.prefix.is_empty() {
        check_name(name.prefix)?;
        if name.namespace.is_none() {
            return Err(refused("a prefix without a namespace"));
        }
    }
    if name.prefix == "xmlns" || (name.prefix.is_empty() && name.local == "xmlns") {
        return Err(refused("namespaces are declared by the document itself"));
    }
    match name.namespace {
        Some("") => Err(refused("an empty namespace")),
        Some(uri) => check_characters(uri),
        None => Ok(()),
    }
}

/// An attribute written the plain way.
fn attribute(prefix: &str, local: &str, value: &str, namespace: Option<String>) -> Attribute {
    Attribute {
        lead: " ".to_owned(),
        prefix: prefix.to_owned(),
        local: local.to_owned(),
        equals: "=".to_owned(),
        quote: '"',
        raw: escape_value(value, '"'),
        value: value.to_owned(),
        namespace,
        named: Vec::new(),
    }
}

fn declaration(prefix: &str, uri: &str) -> Attribute {
    if prefix.is_empty() {
        attribute("", "xmlns", uri, None)
    } else {
        attribute("xmlns", prefix, uri, None)
    }
}

impl XmlDoc {
    /// Sets an attribute, in place when the element has it. A namespace the
    /// element cannot see yet is declared, under the given prefix when that
    /// is free.
    pub fn set_attr(&mut self, node: NodeId, name: Name<'_>, value: &str) -> Result<(), OpcError> {
        check(name)?;
        check_characters(value)?;
        let found = self
            .element(node)
            .attributes
            .iter()
            .position(|a| a.matches(name.namespace, name.local));
        let at = match found {
            Some(at) => {
                let attribute = &mut self.element_mut(node).attributes[at];
                attribute.raw = escape_value(value, attribute.quote);
                value.clone_into(&mut attribute.value);
                at
            }
            None => self.add_attr(node, name, value)?,
        };
        let named = self.named_prefixes(node, name.namespace, name.local, value);
        self.element_mut(node).attributes[at].named = named;
        Ok(())
    }

    /// Appends an attribute and returns where it is.
    fn add_attr(&mut self, node: NodeId, name: Name<'_>, value: &str) -> Result<usize, OpcError> {
        let (prefix, declare) = match name.namespace {
            None => (String::new(), None),
            Some(uri) => self.prefix_for(node, name.prefix, uri)?,
        };
        let at = self.element(node).attributes.len();
        let new = attribute(
            &prefix,
            name.local,
            value,
            name.namespace.map(str::to_owned),
        );
        let attributes = &mut self.element_mut(node).attributes;
        attributes.push(new);
        if let Some(uri) = declare {
            attributes.push(declaration(&prefix, &uri));
        }
        Ok(at)
    }

    /// The prefix an attribute of the namespace `uri` is written with at
    /// `node`, and the namespace to declare for it there.
    fn prefix_for(
        &self,
        node: NodeId,
        preferred: &str,
        uri: &str,
    ) -> Result<(String, Option<String>), OpcError> {
        // A node that is nowhere yet is given its declarations when it is
        // put in.
        let attached = self.is_attached(node);
        if attached {
            let mut at = Some(node);
            while let Some(id) = at {
                for prefix in self
                    .element(id)
                    .attributes
                    .iter()
                    .filter_map(Attribute::declares)
                {
                    if !prefix.is_empty() && self.bound(node, prefix) == Some(uri) {
                        return Ok((prefix.to_owned(), None));
                    }
                }
                at = self.element(id).parent;
            }
        }
        if preferred.is_empty() {
            return Err(refused("an attribute of a namespace needs a prefix"));
        }
        let element = self.element(node);
        let taken = |prefix: &str| {
            let elsewhere = |namespace: &Option<String>| namespace.as_deref() != Some(uri);
            (element.prefix == prefix && elsewhere(&element.namespace))
                || element
                    .attributes
                    .iter()
                    .any(|a| a.prefix == prefix && elsewhere(&a.namespace))
                || (attached && self.bound(node, prefix).is_some_and(|bound| bound != uri))
        };
        let mut prefix = preferred.to_owned();
        let mut number = 0u32;
        while taken(&prefix) {
            number += 1;
            prefix = format!("{preferred}{number}");
        }
        let declare = (attached && self.bound(node, &prefix) != Some(uri)).then(|| uri.to_owned());
        Ok((prefix, declare))
    }

    /// Removes an attribute, if the element has it.
    pub fn remove_attr(&mut self, node: NodeId, namespace: Option<&str>, local: &str) {
        self.element_mut(node)
            .attributes
            .retain(|a| !a.matches(namespace, local));
    }

    /// Replaces the characters inside `node`. Comments and processing
    /// instructions stay; an element that holds elements is refused.
    pub fn set_text(&mut self, node: NodeId, text: &str) -> Result<(), OpcError> {
        check_characters(text)?;
        if self.children(node).next().is_some() {
            return Err(refused("text would replace the elements inside"));
        }
        let content = &mut self.element_mut(node).content;
        let is_text = |c: &Content| matches!(c, Content::Other { chars: Some(_), .. });
        let at = content.iter().position(is_text);
        content.retain(|c| !is_text(c));
        if !text.is_empty() {
            let new = Content::Other {
                raw: escape_text(text),
                chars: Some(text.to_owned()),
            };
            content.insert(at.unwrap_or(content.len()), new);
        }
        Ok(())
    }

    /// Changes the local name of an element, keeping its prefix, attributes
    /// and content.
    pub fn rename(&mut self, node: NodeId, local: &str) -> Result<(), OpcError> {
        check_name(local)?;
        let element = self.element_mut(node);
        local.clone_into(&mut element.local);
        if element.end_tag.is_some() {
            element.end_tag = Some(match element.prefix.as_str() {
                "" => format!("</{local}>"),
                prefix => format!("</{prefix}:{local}>"),
            });
        }
        Ok(())
    }

    /// A new element, not yet anywhere in the document.
    pub fn create_element(&mut self, name: Name<'_>) -> Result<NodeId, OpcError> {
        check(name)?;
        let id = NodeId(self.elements.len());
        self.elements.push(Arc::new(Element {
            parent: None,
            namespace: name.namespace.map(str::to_owned),
            prefix: name.prefix.to_owned(),
            local: name.local.to_owned(),
            attributes: Vec::new(),
            tail: String::new(),
            content: Vec::new(),
            end_tag: None,
        }));
        Ok(id)
    }

    fn is_attached(&self, node: NodeId) -> bool {
        let mut at = node;
        while let Some(parent) = self.element(at).parent {
            at = parent;
        }
        at == self.root
    }

    /// Whether `node` is `ancestor` or lies inside it.
    fn is_within(&self, node: NodeId, ancestor: NodeId) -> bool {
        let mut at = Some(node);
        while let Some(id) = at {
            if id == ancestor {
                return true;
            }
            at = self.element(id).parent;
        }
        false
    }

    /// Whether `node` may become the element child of `parent` numbered `at`.
    fn check_place(&self, parent: NodeId, at: usize, node: NodeId) -> Result<(), OpcError> {
        if node == self.root {
            return Err(refused("the root element stays the root"));
        }
        if self.is_within(parent, node) {
            return Err(refused("an element cannot hold itself"));
        }
        if at > self.children(parent).filter(|c| *c != node).count() {
            return Err(refused("there are not that many elements there"));
        }
        Ok(())
    }

    /// Puts a detached element before the element child numbered `at`, or
    /// after the last one.
    pub fn insert(&mut self, parent: NodeId, at: usize, node: NodeId) -> Result<(), OpcError> {
        if self.element(node).parent.is_some() {
            return Err(refused("the element is already in place: move it"));
        }
        self.check_place(parent, at, node)?;
        self.attach(parent, at, node);
        Ok(())
    }

    fn attach(&mut self, parent: NodeId, at: usize, node: NodeId) {
        let content = &self.element(parent).content;
        let mut elements = content
            .iter()
            .enumerate()
            .filter(|(_, c)| matches!(c, Content::Element(_)))
            .map(|(index, _)| index);
        let index = match elements.clone().nth(at) {
            Some(index) => index,
            None => elements.next_back().map_or(content.len(), |last| last + 1),
        };
        self.element_mut(parent)
            .content
            .insert(index, Content::Element(node));
        self.element_mut(node).parent = Some(parent);
        self.declare_needed(node);
    }

    /// Takes an element, with all that is inside it, out of the document.
    pub fn remove(&mut self, node: NodeId) -> Result<(), OpcError> {
        if node == self.root {
            return Err(refused("the root element stays the root"));
        }
        if self.element(node).parent.is_none() {
            return Err(refused("the element is nowhere"));
        }
        self.detach(node);
        Ok(())
    }

    /// Takes an element out of its parent, if it has one.
    pub(crate) fn detach(&mut self, node: NodeId) {
        if let Some(parent) = self.element_mut(node).parent.take() {
            self.element_mut(parent)
                .content
                .retain(|c| !matches!(c, Content::Element(id) if *id == node));
        }
    }

    /// Moves an element to be the element child of `parent` numbered `at`,
    /// counted without the element itself.
    pub fn move_to(&mut self, node: NodeId, parent: NodeId, at: usize) -> Result<(), OpcError> {
        self.check_place(parent, at, node)?;
        self.detach(node);
        self.attach(parent, at, node);
        Ok(())
    }

    /// A copy of the subtree at `node`, not yet part of the tree.
    pub fn duplicate(&mut self, node: NodeId) -> NodeId {
        let mut copy = Element::clone(self.element(node));
        copy.parent = None;
        let id = NodeId(self.elements.len());
        let content = std::mem::take(&mut copy.content);
        self.elements.push(Arc::new(copy));
        let content = content
            .into_iter()
            .map(|c| match c {
                Content::Element(child) => {
                    let child = self.duplicate(child);
                    self.element_mut(child).parent = Some(id);
                    Content::Element(child)
                }
                other => other,
            })
            .collect();
        self.element_mut(id).content = content;
        id
    }

    /// Copies an element of another document, with all that is inside it. The
    /// copy is detached: [`XmlDoc::insert`] puts it in place.
    pub fn import(&mut self, from: &XmlDoc, node: NodeId) -> NodeId {
        let mut copy = Element::clone(from.element(node));
        copy.parent = None;
        let id = NodeId(self.elements.len());
        let content = std::mem::take(&mut copy.content);
        self.elements.push(Arc::new(copy));
        let content = content
            .into_iter()
            .map(|c| match c {
                Content::Element(child) => {
                    let child = self.import(from, child);
                    self.element_mut(child).parent = Some(id);
                    Content::Element(child)
                }
                other => other,
            })
            .collect();
        self.element_mut(id).content = content;
        id
    }

    /// The namespaces each element of the subtree at `node` is written with:
    /// the element, the prefix and the namespace the prefix has to mean.
    fn needs(&self, node: NodeId) -> Vec<(NodeId, String, Option<String>)> {
        let element = self.element(node);
        let mut needs = vec![(node, element.prefix.clone(), element.namespace.clone())];
        for attribute in element.attributes.iter().filter(|a| a.declares().is_none()) {
            if !attribute.prefix.is_empty() {
                needs.push((node, attribute.prefix.clone(), attribute.namespace.clone()));
            }
            for (prefix, uri) in &attribute.named {
                needs.push((node, prefix.clone(), Some(uri.clone())));
            }
        }
        for child in self.children(node) {
            needs.extend(self.needs(child));
        }
        needs
    }

    /// Declares what the subtree at `node` needs and cannot see where it now
    /// is: once on `node`, unless the subtree means two things by a prefix.
    fn declare_needed(&mut self, node: NodeId) {
        let needs = self.needs(node);
        let mut meanings: BTreeMap<&str, BTreeSet<Option<&str>>> = BTreeMap::new();
        for (_, prefix, uri) in &needs {
            meanings.entry(prefix).or_default().insert(uri.as_deref());
        }
        for (id, prefix, uri) in &needs {
            if self.bound(*id, prefix) == uri.as_deref() {
                continue;
            }
            let declared = |doc: &Self, at| {
                doc.element(at)
                    .attributes
                    .iter()
                    .any(|a| a.declares() == Some(prefix))
            };
            let new = declaration(prefix, uri.as_deref().unwrap_or_default());
            if meanings[prefix.as_str()].len() == 1 && !declared(self, node) {
                self.element_mut(node).attributes.push(new.clone());
            }
            if self.bound(*id, prefix) != uri.as_deref() && !declared(self, *id) {
                self.element_mut(*id).attributes.push(new);
            }
        }
    }
}
