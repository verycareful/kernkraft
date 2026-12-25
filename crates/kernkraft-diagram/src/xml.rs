// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading elements by local name: the diagram parts have one vocabulary in
//! the transitional and the strict namespaces.

use kernkraft_opc::{NodeId, XmlDoc};

pub(crate) fn local(doc: &XmlDoc, node: NodeId) -> &str {
    doc.name(node).local
}

pub(crate) fn child(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    doc.children(node).find(|&c| local(doc, c) == name)
}

pub(crate) fn children<'a>(
    doc: &'a XmlDoc,
    node: NodeId,
    name: &'a str,
) -> impl Iterator<Item = NodeId> + 'a {
    doc.children(node).filter(move |&c| local(doc, c) == name)
}

pub(crate) fn attr<'a>(doc: &'a XmlDoc, node: NodeId, name: &str) -> Option<&'a str> {
    doc.attr(node, None, name)
}

/// The words of an attribute that holds a list.
pub(crate) fn list(doc: &XmlDoc, node: NodeId, name: &str) -> Vec<String> {
    attr(doc, node, name)
        .map(|v| v.split_ascii_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

pub(crate) fn number(doc: &XmlDoc, node: NodeId, name: &str) -> Option<f64> {
    attr(doc, node, name)
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

pub(crate) fn boolean(doc: &XmlDoc, node: NodeId, name: &str) -> bool {
    matches!(attr(doc, node, name), Some("1" | "true"))
}
