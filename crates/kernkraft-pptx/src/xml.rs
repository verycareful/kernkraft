// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading PresentationML parts (ECMA-376 Part 1, 19; Part 4 for the
//! transitional namespaces).

use std::sync::Arc;

use kernkraft_opc::{Limits, NodeId, PartName, XmlDoc};

use crate::PptxError;

const PRESENTATION: [&str; 2] = [
    "http://schemas.openxmlformats.org/presentationml/2006/main",
    "http://purl.oclc.org/ooxml/presentationml/main",
];
const DRAWING: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];
pub(crate) const RELATIONSHIPS: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];
/// The drawing that PowerPoint keeps of a diagram, whose elements are those of
/// a slide's shapes (MS-ODRAWXML, the diagram drawing part).
const DIAGRAM_DRAWING: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";

/// EMUs in a point: 914400 to the inch (20.1.2.1), 72 points to the inch.
pub const EMU_PER_POINT: f64 = 12_700.0;
/// The parts of a degree in `ST_Angle` (20.1.10.3).
const ANGLE_UNITS: f64 = 60_000.0;

pub fn parse(part: &PartName, bytes: &[u8], limits: &Limits) -> Result<XmlDoc, PptxError> {
    XmlDoc::parse(Arc::from(bytes), limits).map_err(|e| PptxError::Malformed {
        part: part.as_str().to_owned(),
        why: e.to_string(),
    })
}

pub fn local(doc: &XmlDoc, node: NodeId) -> &str {
    doc.name(node).local
}

fn namespace_in(doc: &XmlDoc, node: NodeId, namespaces: &[&str]) -> bool {
    doc.name(node)
        .namespace
        .is_some_and(|n| namespaces.contains(&n))
}

/// Whether the element is PresentationML's, or a diagram drawing's, which
/// names its shapes the same way.
pub fn is_presentation(doc: &XmlDoc, node: NodeId) -> bool {
    namespace_in(doc, node, &PRESENTATION) || namespace_in(doc, node, &[DIAGRAM_DRAWING])
}

/// The first PresentationML child called `name`.
pub fn child(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    doc.children(node)
        .find(|&c| local(doc, c) == name && is_presentation(doc, c))
}

/// The first DrawingML child called `name`.
pub fn a_child(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    doc.children(node)
        .find(|&c| local(doc, c) == name && namespace_in(doc, c, &DRAWING))
}

/// The first element at the end of the path of PresentationML names.
pub fn path(doc: &XmlDoc, node: NodeId, names: &[&str]) -> Option<NodeId> {
    names.iter().try_fold(node, |at, name| child(doc, at, name))
}

pub fn attr<'a>(doc: &'a XmlDoc, node: NodeId, name: &str) -> Option<&'a str> {
    doc.attr(node, None, name)
}

/// The `r:` attribute `name`, a relationship id.
pub fn related<'a>(doc: &'a XmlDoc, node: NodeId, name: &str) -> Option<&'a str> {
    RELATIONSHIPS
        .iter()
        .find_map(|ns| doc.attr(node, Some(ns), name))
}

pub fn number<T: std::str::FromStr>(doc: &XmlDoc, node: NodeId, name: &str) -> Option<T> {
    attr(doc, node, name).and_then(|v| v.parse().ok())
}

/// An `xsd:boolean` attribute.
pub fn flag(doc: &XmlDoc, node: NodeId, name: &str) -> Option<bool> {
    match attr(doc, node, name)? {
        "1" | "true" | "on" => Some(true),
        "0" | "false" | "off" => Some(false),
        _ => None,
    }
}

/// A length in EMU, as points.
pub fn points(doc: &XmlDoc, node: NodeId, name: &str) -> Option<f64> {
    number::<i64>(doc, node, name).map(|v| v as f64 / EMU_PER_POINT)
}

/// An `ST_Angle` attribute, as degrees.
pub fn degrees(doc: &XmlDoc, node: NodeId, name: &str) -> Option<f64> {
    number::<i64>(doc, node, name).map(|v| v as f64 / ANGLE_UNITS)
}

/// Whether the element is DrawingML's.
pub fn is_drawing(doc: &XmlDoc, node: NodeId) -> bool {
    namespace_in(doc, node, &DRAWING)
}

/// Whether the part is written in the strict namespaces.
pub fn is_strict(doc: &XmlDoc) -> bool {
    let root = doc.name(doc.root()).namespace;
    // A theme's root is DrawingML's.
    root == Some(PRESENTATION[1]) || root == Some(DRAWING[1])
}

/// `doc` written in the strict namespaces or the transitional ones, for what
/// is copied from it into a part written that way. `None` where it is already.
pub fn in_form(doc: &XmlDoc, strict: bool) -> Result<Option<XmlDoc>, PptxError> {
    if is_strict(doc) == strict {
        return Ok(None);
    }
    let (from, to) = (usize::from(!strict), usize::from(strict));
    let Ok(text) = String::from_utf8(doc.to_bytes()) else {
        return Err(PptxError::Unsupported(
            "a theme in another form and not in UTF-8".to_owned(),
        ));
    };
    let text = text
        .replace(DRAWING[from], DRAWING[to])
        .replace(RELATIONSHIPS[from], RELATIONSHIPS[to]);
    Ok(Some(XmlDoc::parse(
        text.into_bytes().into(),
        &Default::default(),
    )?))
}
