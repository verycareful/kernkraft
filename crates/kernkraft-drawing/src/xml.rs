// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading DrawingML elements and their attribute values.

use kernkraft_opc::{NodeId, XmlDoc};

use crate::DrawingError;

/// The DrawingML namespace in transitional and strict documents (ECMA-376
/// Part 1, 20.1 and Part 4).
const NAMESPACES: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];

/// The parts in 100000 of `ST_Percentage` written as a number.
const PERCENT_UNITS: f64 = 100_000.0;

/// The parts of a degree in `ST_Angle` (20.1.10.3).
pub(crate) const ANGLE_UNITS: f64 = 60_000.0;

/// EMUs in a point: 914400 to the inch (20.1.2.1), 72 points to the inch.
pub(crate) const EMU_PER_POINT: f64 = 12_700.0;

pub(crate) fn local(doc: &XmlDoc, node: NodeId) -> &str {
    doc.name(node).local
}

pub(crate) fn in_drawing(doc: &XmlDoc, node: NodeId) -> bool {
    doc.name(node)
        .namespace
        .is_some_and(|n| NAMESPACES.contains(&n))
}

/// The DrawingML elements inside `node`, in order.
pub(crate) fn elements(doc: &XmlDoc, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    doc.children(node).filter(move |&c| in_drawing(doc, c))
}

pub(crate) fn child(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    elements(doc, node).find(|&c| local(doc, c) == name)
}

pub(crate) fn required_child(
    doc: &XmlDoc,
    node: NodeId,
    name: &'static str,
) -> Result<NodeId, DrawingError> {
    child(doc, node, name).ok_or_else(|| missing(doc, node, name))
}

pub(crate) fn missing(doc: &XmlDoc, node: NodeId, name: &'static str) -> DrawingError {
    DrawingError::Missing {
        element: local(doc, node).to_owned(),
        name,
    }
}

pub(crate) fn bad(doc: &XmlDoc, node: NodeId, name: &'static str, value: &str) -> DrawingError {
    DrawingError::BadValue {
        element: local(doc, node).to_owned(),
        name,
        value: value.to_owned(),
    }
}

pub(crate) fn attr<'a>(doc: &'a XmlDoc, node: NodeId, name: &str) -> Option<&'a str> {
    doc.attr(node, None, name)
}

pub(crate) fn required<'a>(
    doc: &'a XmlDoc,
    node: NodeId,
    name: &'static str,
) -> Result<&'a str, DrawingError> {
    attr(doc, node, name).ok_or_else(|| missing(doc, node, name))
}

/// An attribute read by `parse`, or `None` where it is absent.
pub(crate) fn optional<T>(
    doc: &XmlDoc,
    node: NodeId,
    name: &'static str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>, DrawingError> {
    attr(doc, node, name)
        .map(|v| parse(v).ok_or_else(|| bad(doc, node, name, v)))
        .transpose()
}

pub(crate) fn needed<T>(
    doc: &XmlDoc,
    node: NodeId,
    name: &'static str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<T, DrawingError> {
    optional(doc, node, name, parse)?.ok_or_else(|| missing(doc, node, name))
}

fn finite(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A percentage as a share of one: `50000` in transitional documents, `50%`
/// in strict ones (22.9.2.9).
pub(crate) fn percent(text: &str) -> Option<f64> {
    match text.strip_suffix('%') {
        Some(number) => finite(number).map(|v| v / 100.0),
        None => finite(text).map(|v| v / PERCENT_UNITS),
    }
}

/// An angle in degrees.
pub(crate) fn angle(text: &str) -> Option<f64> {
    finite(text).map(|v| v / ANGLE_UNITS)
}

/// A length in EMUs, which strict documents may write with a unit
/// (22.9.2.15).
pub(crate) fn emu(text: &str) -> Option<f64> {
    const UNITS: [(&str, f64); 6] = [
        ("mm", 36_000.0),
        ("cm", 360_000.0),
        ("in", 914_400.0),
        ("pt", EMU_PER_POINT),
        ("pc", 12.0 * EMU_PER_POINT),
        ("pi", 12.0 * EMU_PER_POINT),
    ];
    UNITS
        .iter()
        .find_map(|&(unit, size)| Some(finite(text.strip_suffix(unit)?)? * size))
        .or_else(|| finite(text))
}

/// A length in EMUs as points.
pub(crate) fn points(text: &str) -> Option<f64> {
    emu(text).map(|v| v / EMU_PER_POINT)
}

pub(crate) fn boolean(text: &str) -> Option<bool> {
    match text {
        "1" | "true" | "on" => Some(true),
        "0" | "false" | "off" => Some(false),
        _ => None,
    }
}
