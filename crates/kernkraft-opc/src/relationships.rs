// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Relationships parts (ECMA-376 Part 2 section 6.5). A target inside the
//! package is a URI reference resolved against the source's name (section 6.4;
//! RFC 3986 section 5.2).

use std::collections::HashSet;
use std::sync::Arc;

use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};

use crate::markup::{self, required};
use crate::{Limits, Name, NodeId, OpcError, PartName, XmlDoc};

const NAMESPACE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// The content type of a relationships part (section 6.5.2.1).
pub(crate) const CONTENT_TYPE: &str = "application/vnd.openxmlformats-package.relationships+xml";

/// A relationships part with nothing in it.
const EMPTY: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    "\r\n",
    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#,
);

/// What a URI reference cannot hold as it is, beside non-ASCII characters. A
/// `%` is left: a name is kept as it was written.
const ESCAPED: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}')
    .add(b'^')
    .add(b'\\');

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
    /// A target meant to be inside the package that names no part, such as a
    /// web address without `TargetMode="External"`: what it is written as. The
    /// rest of the part is read; a link with such a target does nothing, and
    /// the user is told.
    Broken(String),
}

/// Whether `name` is one kept for a relationships part (section 6.2.2.2).
pub(crate) fn is_part(name: &PartName) -> bool {
    let mut segments = name.as_str().rsplit('/');
    let last = segments.next().unwrap_or_default().to_ascii_lowercase();
    let folder = segments.next().unwrap_or_default();
    last.ends_with(".rels") && folder.eq_ignore_ascii_case("_rels")
}

/// `target` as a reference from the part `source`, or from the package.
fn reference(source: Option<&PartName>, target: &PartName) -> String {
    let segments = |name: &'_ PartName| -> Vec<String> {
        name.as_str()
            .split('/')
            .skip(1)
            .map(str::to_owned)
            .collect()
    };
    let mut folder = source.map(segments).unwrap_or_default();
    folder.pop();
    let target = segments(target);
    let shared = folder
        .iter()
        .zip(target.iter().take(target.len().saturating_sub(1)))
        .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
        .count();
    let mut out = "../".repeat(folder.len() - shared);
    let rest = target[shared..].join("/");
    let rest = utf8_percent_encode(&rest, ESCAPED).to_string();
    // A colon in the first segment would be read as a scheme.
    if out.is_empty() && rest.split('/').next().is_some_and(|s| s.contains(':')) {
        out.push_str("./");
    }
    out + &rest
}

/// The relationships part `held`, or a new one, with one more relationship,
/// and that relationship's id.
pub(crate) fn add(
    held: Option<&[u8]>,
    part: &PartName,
    source: Option<&PartName>,
    kind: &str,
    target: &Target,
    limits: &Limits,
) -> Result<(Vec<u8>, String), OpcError> {
    let mut doc = match held {
        Some(bytes) => markup::parse(bytes, part.as_str(), limits, NAMESPACE, "Relationships")?,
        None => XmlDoc::parse(Arc::from(EMPTY.as_bytes()), limits)?,
    };
    let id = free_id(&doc);
    append(&mut doc, source, &id, kind, target)?;
    Ok((doc.to_bytes(), id))
}

/// The relationships part `held`, or a new one, holding `wanted`. Those of
/// `read` that are wanted unchanged keep their elements.
pub(crate) fn set(
    held: Option<&[u8]>,
    part: &PartName,
    source: Option<&PartName>,
    read: &[Relationship],
    wanted: &[Relationship],
    limits: &Limits,
) -> Result<Vec<u8>, OpcError> {
    let mut doc = match held {
        Some(bytes) => markup::parse(bytes, part.as_str(), limits, NAMESPACE, "Relationships")?,
        None => XmlDoc::parse(Arc::from(EMPTY.as_bytes()), limits)?,
    };
    let kept: HashSet<&str> = wanted
        .iter()
        .filter(|w| read.contains(w))
        .map(|w| w.id.as_str())
        .collect();
    let gone: Vec<NodeId> = doc
        .children(doc.root())
        .filter(|&node| {
            doc.attr(node, None, "Id")
                .is_some_and(|id| !kept.contains(id))
        })
        .collect();
    for node in gone {
        doc.remove(node)?;
    }
    for one in wanted.iter().filter(|w| !kept.contains(w.id.as_str())) {
        append(&mut doc, source, &one.id, &one.kind, &one.target)?;
    }
    Ok(doc.to_bytes())
}

fn append(
    doc: &mut XmlDoc,
    source: Option<&PartName>,
    id: &str,
    kind: &str,
    target: &Target,
) -> Result<(), OpcError> {
    let (written, external) = match target {
        Target::Part(name) => (reference(source, name), false),
        Target::External(address) => (address.clone(), true),
        Target::Broken(written) => (written.clone(), false),
    };
    let root = doc.root();
    let prefix = doc.name(root).prefix.to_owned();
    let node = doc.create_element(Name {
        namespace: Some(NAMESPACE),
        prefix: &prefix,
        local: "Relationship",
    })?;
    let mode = external.then_some(("TargetMode", "External"));
    let attributes = [("Id", id), ("Type", kind), ("Target", &written)];
    for (local, value) in attributes.into_iter().chain(mode) {
        let name = Name {
            namespace: None,
            prefix: "",
            local,
        };
        doc.set_attr(node, name, value)?;
    }
    let end = doc.children(root).count();
    doc.insert(root, end, node)?;
    Ok(())
}

/// An id that nothing in the part has: `rId` and the number after the highest
/// one in use.
fn free_id(doc: &XmlDoc) -> String {
    let mut used = HashSet::new();
    let mut open = vec![doc.root()];
    while let Some(node) = open.pop() {
        used.extend(doc.attr(node, None, "Id"));
        open.extend(doc.children(node));
    }
    let highest = used
        .iter()
        .filter_map(|id| id.strip_prefix("rId")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let mut number = highest.saturating_add(1);
    loop {
        let id = format!("rId{number}");
        if !used.contains(id.as_str()) {
            return id;
        }
        number = number.wrapping_add(1);
    }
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
        None | Some("Internal") => match resolve(source, written) {
            Some(part) => Target::Part(part),
            None => Target::Broken(written.to_owned()),
        },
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
fn resolve(source: Option<&PartName>, target: &str) -> Option<PartName> {
    let path = target.split(['?', '#']).next().unwrap_or_default();
    let first = path.split('/').next().unwrap_or_default();
    // A colon in the first segment makes it a scheme: an absolute address.
    if target.is_empty() || first.contains(':') {
        return None;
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
    PartName::new(&format!("/{}", segments.join("/"))).ok()
}
