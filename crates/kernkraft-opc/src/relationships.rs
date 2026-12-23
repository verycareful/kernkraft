// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Relationships parts (ECMA-376 Part 2). A target inside the package is a
//! URI reference resolved against the source's name (RFC 3986 section 5.2).

use std::collections::HashSet;

use crate::markup::{self, required};
use crate::{Limits, NodeId, OpcError, PartName, XmlDoc};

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
    let part = part.as_str();
    let doc = markup::parse(bytes, part, limits, NAMESPACE, "Relationships")?;
    let mut found = Vec::new();
    let mut ids = HashSet::new();
    for node in markup::elements(&doc, NAMESPACE) {
        if doc.name(node).local != "Relationship" {
            continue;
        }
        let relationship = one(&doc, node, source).and_then(|r| {
            if ids.insert(r.id.clone()) {
                Ok(r)
            } else {
                Err(format!("the id {} is used twice", r.id))
            }
        });
        found.push(relationship.map_err(|why| OpcError::Malformed {
            part: part.to_owned(),
            why,
        })?);
    }
    Ok(found)
}

/// One `Relationship` element.
fn one(doc: &XmlDoc, node: NodeId, source: Option<&PartName>) -> Result<Relationship, String> {
    let written = required(doc, node, "Target")?;
    let target = match doc.attr(node, None, "TargetMode") {
        Some("External") => Target::External(written.to_owned()),
        None | Some("Internal") => Target::Part(resolve(source, written)?),
        Some(other) => return Err(format!("unknown target mode {other}")),
    };
    Ok(Relationship {
        id: required(doc, node, "Id")?.to_owned(),
        kind: required(doc, node, "Type")?.to_owned(),
        target,
    })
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
