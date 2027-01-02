// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `[Content_Types].xml` (ECMA-376 Part 2 section 7.2.3): a type for each
//! extension, and overrides for single parts.

use std::collections::BTreeMap;

use crate::markup::{self, required};
use crate::{Limits, Name, NodeId, OpcError, PartName, XmlDoc};

/// The entry the types are in (section 7.3.7). Its brackets keep it from being
/// a part.
pub(crate) const ENTRY: &str = "[Content_Types].xml";

const NAMESPACE: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

#[derive(Debug, Clone)]
pub(crate) struct ContentTypes {
    doc: XmlDoc,
    changed: bool,
    /// By extension, in lower case.
    defaults: BTreeMap<String, String>,
    overrides: BTreeMap<PartName, String>,
}

impl ContentTypes {
    pub(crate) fn read(bytes: &[u8], limits: &Limits) -> Result<Self, OpcError> {
        let doc = markup::parse(bytes, ENTRY, limits, NAMESPACE, "Types")?;
        let mut defaults = BTreeMap::new();
        let mut overrides = BTreeMap::new();
        for node in markup::elements(&doc, NAMESPACE) {
            add(&doc, node, &mut defaults, &mut overrides).map_err(|why| OpcError::Malformed {
                part: ENTRY.to_owned(),
                why,
            })?;
        }
        Ok(Self {
            doc,
            changed: false,
            defaults,
            overrides,
        })
    }

    /// The type of a part, by the steps of section 7.2.3.5.
    pub(crate) fn of(&self, name: &PartName) -> Option<&str> {
        self.overrides
            .get(name)
            .or_else(|| self.defaults.get(&name.extension()?))
            .map(String::as_str)
    }

    /// Whether the list is no longer what was read.
    pub(crate) fn changed(&self) -> bool {
        self.changed
    }

    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        self.doc.to_bytes()
    }

    /// The `Override` elements for `name`.
    fn overrides_of<'a>(&'a self, name: &'a PartName) -> impl Iterator<Item = NodeId> + 'a {
        markup::elements(&self.doc, NAMESPACE).filter(move |&node| {
            self.doc.name(node).local == "Override"
                && self
                    .doc
                    .attr(node, None, "PartName")
                    .and_then(|written| PartName::new(written).ok())
                    .is_some_and(|written| written == *name)
        })
    }

    /// Says that `name` is of `kind`, where the list does not say so already
    /// (section 7.2.3.4).
    pub(crate) fn register(&mut self, name: &PartName, kind: &str) -> Result<(), OpcError> {
        if self
            .of(name)
            .is_some_and(|held| held.eq_ignore_ascii_case(kind))
        {
            return Ok(());
        }
        let plain = |local| Name {
            namespace: None,
            prefix: "",
            local,
        };
        let found: Vec<NodeId> = self.overrides_of(name).collect();
        for &node in &found {
            self.doc.set_attr(node, plain("ContentType"), kind)?;
        }
        if found.is_empty() {
            let root = self.doc.root();
            let prefix = self.doc.name(root).prefix.to_owned();
            let node = self.doc.create_element(Name {
                namespace: Some(NAMESPACE),
                prefix: &prefix,
                local: "Override",
            })?;
            self.doc.set_attr(node, plain("PartName"), name.as_str())?;
            self.doc.set_attr(node, plain("ContentType"), kind)?;
            let end = self.doc.children(root).count();
            self.doc.insert(root, end, node)?;
        }
        self.overrides.insert(name.clone(), kind.to_owned());
        self.changed = true;
        Ok(())
    }

    /// Takes out what the list says of `name` alone.
    pub(crate) fn forget(&mut self, name: &PartName) {
        if self.overrides.remove(name).is_none() {
            return;
        }
        let found: Vec<NodeId> = self.overrides_of(name).collect();
        for node in found {
            self.doc.detach(node);
        }
        self.changed = true;
    }
}

/// Takes in one `Default` or `Override`.
fn add(
    doc: &XmlDoc,
    node: NodeId,
    defaults: &mut BTreeMap<String, String>,
    overrides: &mut BTreeMap<PartName, String>,
) -> Result<(), String> {
    let value = |attribute| required(doc, node, attribute);
    // Saying the same thing twice is harmless; two types for one thing leave
    // none to choose.
    let kept = match doc.name(node).local {
        "Default" => {
            let extension = value("Extension")?.to_ascii_lowercase();
            let kind = value("ContentType")?;
            defaults.entry(extension).or_insert_with(|| kind.to_owned()) == kind
        }
        "Override" => {
            let name = PartName::new(value("PartName")?).map_err(|e| e.to_string())?;
            let kind = value("ContentType")?;
            overrides.entry(name).or_insert_with(|| kind.to_owned()) == kind
        }
        _ => true,
    };
    if kept {
        Ok(())
    } else {
        Err("one name is given two content types".to_owned())
    }
}
