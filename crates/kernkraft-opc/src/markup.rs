// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The XML of the type list and of relationships.

use std::sync::Arc;

use crate::{Limits, NodeId, OpcError, XmlDoc};

/// Parses the XML of `part` and checks that its root is `root` in
/// `namespace`.
pub(crate) fn parse(
    bytes: &[u8],
    part: &str,
    limits: &Limits,
    namespace: &str,
    root: &str,
) -> Result<XmlDoc, OpcError> {
    let refused = |why: String| OpcError::Malformed {
        part: part.to_owned(),
        why,
    };
    let doc = XmlDoc::parse(Arc::from(bytes), limits).map_err(|error| match error {
        OpcError::Malformed { why, .. } => refused(why),
        other => other,
    })?;
    let name = doc.name(doc.root());
    if name.namespace != Some(namespace) || name.local != root {
        return Err(refused(format!("its root is not {root}")));
    }
    Ok(doc)
}

/// The root's child elements in `namespace`.
pub(crate) fn elements<'a>(
    doc: &'a XmlDoc,
    namespace: &'a str,
) -> impl Iterator<Item = NodeId> + 'a {
    doc.children(doc.root())
        .filter(move |id| doc.name(*id).namespace == Some(namespace))
}

/// An attribute the schema requires.
pub(crate) fn required<'a>(
    doc: &'a XmlDoc,
    node: NodeId,
    attribute: &str,
) -> Result<&'a str, String> {
    doc.attr(node, None, attribute)
        .ok_or_else(|| format!("{} without {attribute}", doc.name(node).local))
}
