// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Relationships parts (ECMA-376 Part 2). A target inside the package is a
//! URI reference resolved against the source's name (RFC 3986 section 5.2).

use std::collections::HashSet;

use crate::markup::{self, required};
use crate::{Limits, OpcError, PartName};

const NAMESPACE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// One relationship of a package or a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relationship {
    pub id: String,
    pub kind: String,
    pub target: Target,
}

/// What a relationship points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Part(PartName),
    /// An address outside the package. It is data: nothing here opens it.
    External(String),
}

/// The part that holds the relationships of `of`, or of the package.
pub(crate) fn part_of(of: Option<&PartName>) -> Result<PartName, OpcError> {
    let source = of.map_or("/", PartName::as_str);
    let (folder, file) = source.rsplit_once('/').unwrap_or(("", source));
    PartName::new(&format!("{folder}/_rels/{file}.rels"))
}

pub(crate) fn read(
    bytes: &[u8],
    part: &PartName,
    source: Option<&PartName>,
    limits: &Limits,
) -> Result<Vec<Relationship>, OpcError> {
    let mut found = Vec::new();
    let mut ids = HashSet::new();
    let part = part.as_str();
    markup::children(bytes, part, limits, NAMESPACE, "Relationships", |node| {
        if node.tag_name().name() != "Relationship" {
            return Ok(());
        }
        let id = required(node, "Id")?;
        if !ids.insert(id.to_owned()) {
            return Err(format!("the id {id} is used twice"));
        }
        let written = required(node, "Target")?;
        let target = match node.attribute("TargetMode") {
            Some("External") => Target::External(written.to_owned()),
            None | Some("Internal") => Target::Part(resolve(source, written)?),
            Some(other) => return Err(format!("unknown target mode {other}")),
        };
        found.push(Relationship {
            id: id.to_owned(),
            kind: required(node, "Type")?.to_owned(),
            target,
        });
        Ok(())
    })?;
    Ok(found)
}

/// The part an internal target names. A query or fragment points within the
/// part and is dropped.
fn resolve(source: Option<&PartName>, target: &str) -> Result<PartName, String> {
    let refused = || format!("{target:?} does not name a part");
    let path = target.split(['?', '#']).next().unwrap_or_default();
    let first = path.split('/').next().unwrap_or_default();
    // A colon in the first segment makes it a scheme: an absolute address.
    if target.is_empty() || first.contains(':') {
        return Err(refused());
    }
    let base = source.map_or("/", PartName::as_str);
    let joined = if path.is_empty() {
        base.to_owned()
    } else if path.starts_with('/') {
        path.to_owned()
    } else {
        let folder = base.rsplit_once('/').map_or("", |(folder, _)| folder);
        format!("{folder}/{path}")
    };
    let mut segments = Vec::new();
    for segment in joined.split('/').skip(1) {
        match segment {
            "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    PartName::new(&format!("/{}", segments.join("/"))).map_err(|_| refused())
}
