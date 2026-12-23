// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `[Content_Types].xml` (ECMA-376 Part 2): a type for each extension, and
//! overrides for single parts.

use std::collections::BTreeMap;

use crate::markup::{self, required};
use crate::{Limits, NodeId, OpcError, PartName, XmlDoc};

/// The entry the types are in. Its brackets keep it from being a part.
pub(crate) const ENTRY: &str = "[Content_Types].xml";

const NAMESPACE: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

#[derive(Debug, Default)]
pub(crate) struct ContentTypes {
    /// By extension, in lower case.
    defaults: BTreeMap<String, String>,
    overrides: BTreeMap<PartName, String>,
}

impl ContentTypes {
    pub(crate) fn read(bytes: &[u8], limits: &Limits) -> Result<Self, OpcError> {
        let doc = markup::parse(bytes, ENTRY, limits, NAMESPACE, "Types")?;
        let mut types = Self::default();
        for node in markup::elements(&doc, NAMESPACE) {
            types.add(&doc, node).map_err(|why| OpcError::Malformed {
                part: ENTRY.to_owned(),
                why,
            })?;
        }
        Ok(types)
    }

    /// Takes in one `Default` or `Override`.
    fn add(&mut self, doc: &XmlDoc, node: NodeId) -> Result<(), String> {
        let value = |attribute| required(doc, node, attribute);
        // Saying the same thing twice is harmless; two types for one thing
        // leave none to choose.
        let kept = match doc.name(node).local {
            "Default" => {
                let extension = value("Extension")?.to_ascii_lowercase();
                let kind = value("ContentType")?;
                self.defaults
                    .entry(extension)
                    .or_insert_with(|| kind.to_owned())
                    == kind
            }
            "Override" => {
                let name = PartName::new(value("PartName")?).map_err(|e| e.to_string())?;
                let kind = value("ContentType")?;
                self.overrides
                    .entry(name)
                    .or_insert_with(|| kind.to_owned())
                    == kind
            }
            _ => true,
        };
        if kept {
            Ok(())
        } else {
            Err("one name is given two content types".to_owned())
        }
    }

    pub(crate) fn of(&self, name: &PartName) -> Option<&str> {
        self.overrides
            .get(name)
            .or_else(|| self.defaults.get(&name.extension()?))
            .map(String::as_str)
    }
}
