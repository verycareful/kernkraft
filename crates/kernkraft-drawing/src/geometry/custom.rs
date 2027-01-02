// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Geometry written in the document: `custGeom` and the adjustments of
//! `prstGeom` (ECMA-376 Part 1, 20.1.9).

use std::borrow::Cow;

use kernkraft_opc::{NodeId, XmlDoc};

use super::definition::{
    AxisSpec, Command, Definition, Guide, HandleSpec, PathSpec, Site, Spot, Text,
};
use super::PathFill;
use crate::xml;
use crate::DrawingError;

fn text(doc: &XmlDoc, node: NodeId, name: &'static str) -> Result<Text, DrawingError> {
    Ok(Cow::Owned(xml::required(doc, node, name)?.to_owned()))
}

fn or_zero(doc: &XmlDoc, node: NodeId, name: &str) -> Text {
    Cow::Owned(xml::attr(doc, node, name).unwrap_or("0").to_owned())
}

/// What `each` makes of every element inside the child `name`, where there is
/// one.
fn list<T: Clone>(
    doc: &XmlDoc,
    node: NodeId,
    name: &str,
    each: impl Fn(&XmlDoc, NodeId) -> Result<T, DrawingError>,
) -> Result<Cow<'static, [T]>, DrawingError> {
    let Some(inside) = xml::child(doc, node, name) else {
        return Ok(Cow::Owned(Vec::new()));
    };
    xml::elements(doc, inside)
        .map(|e| each(doc, e))
        .collect::<Result<Vec<_>, _>>()
        .map(Cow::Owned)
}

pub(super) fn guide(doc: &XmlDoc, node: NodeId) -> Result<Guide, DrawingError> {
    Ok(Guide {
        name: text(doc, node, "name")?,
        formula: text(doc, node, "fmla")?,
    })
}

/// The adjustments in the `avLst` of `node`.
pub(super) fn adjustments(
    doc: &XmlDoc,
    node: NodeId,
) -> Result<Cow<'static, [Guide]>, DrawingError> {
    list(doc, node, "avLst", guide)
}

fn spot(doc: &XmlDoc, node: NodeId) -> Result<Spot, DrawingError> {
    Ok(Spot {
        x: text(doc, node, "x")?,
        y: text(doc, node, "y")?,
    })
}

fn site(doc: &XmlDoc, node: NodeId) -> Result<Site, DrawingError> {
    Ok(Site {
        angle: text(doc, node, "ang")?,
        at: spot(doc, xml::required_child(doc, node, "pos")?)?,
    })
}

fn handle(doc: &XmlDoc, node: NodeId) -> Result<HandleSpec, DrawingError> {
    let polar = xml::local(doc, node) == "ahPolar";
    let axis = |name: &str, min: &str, max: &str| {
        xml::attr(doc, node, name).map(|guide| AxisSpec {
            guide: Cow::Owned(guide.to_owned()),
            min: or_zero(doc, node, min),
            max: or_zero(doc, node, max),
        })
    };
    let (first, second) = if polar {
        (
            axis("gdRefR", "minR", "maxR"),
            axis("gdRefAng", "minAng", "maxAng"),
        )
    } else {
        (
            axis("gdRefX", "minX", "maxX"),
            axis("gdRefY", "minY", "maxY"),
        )
    };
    Ok(HandleSpec {
        at: spot(doc, xml::required_child(doc, node, "pos")?)?,
        polar,
        first,
        second,
    })
}

fn command(doc: &XmlDoc, node: NodeId) -> Result<Command, DrawingError> {
    let spots = xml::elements(doc, node)
        .map(|e| spot(doc, e))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(match (xml::local(doc, node), &spots[..]) {
        ("moveTo", [a]) => Command::Move(a.clone()),
        ("lnTo", [a]) => Command::Line(a.clone()),
        ("quadBezTo", [a, b]) => Command::Quad(a.clone(), b.clone()),
        ("cubicBezTo", [a, b, c]) => Command::Cubic(a.clone(), b.clone(), c.clone()),
        ("arcTo", []) => Command::Arc(
            text(doc, node, "wR")?,
            text(doc, node, "hR")?,
            text(doc, node, "stAng")?,
            text(doc, node, "swAng")?,
        ),
        ("close", []) => Command::Close,
        (other, _) => return Err(xml::bad(doc, node, "command", other)),
    })
}

fn path(doc: &XmlDoc, node: NodeId) -> Result<PathSpec, DrawingError> {
    let size = |name| xml::optional(doc, node, name, xml::emu).map(Option::unwrap_or_default);
    let fill = xml::optional(doc, node, "fill", |v| {
        Some(match v {
            "none" => PathFill::None,
            "norm" => PathFill::Normal,
            "lighten" => PathFill::Lighten,
            "lightenLess" => PathFill::LightenLess,
            "darken" => PathFill::Darken,
            "darkenLess" => PathFill::DarkenLess,
            _ => return None,
        })
    })?;
    let commands = xml::elements(doc, node)
        .map(|e| command(doc, e))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PathSpec {
        width: size("w")?,
        height: size("h")?,
        fill: fill.unwrap_or(PathFill::Normal),
        stroke: xml::optional(doc, node, "stroke", xml::boolean)?.unwrap_or(true),
        commands: Cow::Owned(commands),
    })
}

/// A `custGeom` element.
pub(super) fn definition(doc: &XmlDoc, node: NodeId) -> Result<Definition, DrawingError> {
    let text_box = xml::child(doc, node, "rect")
        .map(|r| -> Result<[Text; 4], DrawingError> {
            Ok([
                text(doc, r, "l")?,
                text(doc, r, "t")?,
                text(doc, r, "r")?,
                text(doc, r, "b")?,
            ])
        })
        .transpose()?;
    Ok(Definition {
        adjustments: adjustments(doc, node)?,
        guides: list(doc, node, "gdLst", guide)?,
        text_box,
        connections: list(doc, node, "cxnLst", site)?,
        handles: list(doc, node, "ahLst", handle)?,
        paths: list(doc, node, "pathLst", path)?,
    })
}
