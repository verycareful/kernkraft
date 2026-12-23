// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `[Content_Types].xml` (ECMA-376 Part 2): a type for each extension, and
//! overrides for single parts.

use std::collections::BTreeMap;

use crate::markup::{self, required};
use crate::{Limits, OpcError, PartName};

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
        let mut types = Self::default();
        markup::children(bytes, ENTRY, limits, NAMESPACE, "Types", |node| {
            let value = |attribute| required(node, attribute);
            // Saying the same thing twice is harmless; two types for one
            // thing leave none to choose.
            let kept = match node.tag_name().name() {
                "Default" => {
                    let extension = value("Extension")?.to_ascii_lowercase();
                    let kind = value("ContentType")?;
                    types
                        .defaults
                        .entry(extension)
                        .or_insert_with(|| kind.to_owned())
                        == kind
                }
                "Override" => {
                    let name = PartName::new(value("PartName")?).map_err(|e| e.to_string())?;
                    let kind = value("ContentType")?;
                    types
                        .overrides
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
        })?;
        Ok(types)
    }

    pub(crate) fn of(&self, name: &PartName) -> Option<&str> {
        self.overrides
            .get(name)
            .or_else(|| self.defaults.get(&name.extension()?))
            .map(String::as_str)
    }
}
