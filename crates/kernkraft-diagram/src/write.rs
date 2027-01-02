// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The drawing part (MS-ODRAWXML, `drawing`): the placed layout nodes as the
//! shapes PowerPoint stores, with their fills, styles and text.

use std::collections::HashMap;
use std::sync::Arc;

use kernkraft_drawing::{adjustment_values, outline, Adjustments, Geometry, Size};
use kernkraft_opc::{Limits, Name, NodeId, XmlDoc};

use crate::expand::Tree;
use crate::place::{Frame, Placer};
use crate::style;
use crate::text::{self, TextBox};
use crate::{xml, Diagram, DiagramError, Measure};

const EMU_PER_POINT: f64 = 12_700.0;
const DRAWING_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const DIAGRAM_DRAWING_NS: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";
/// A preset adjustment's whole, and an angle's units for one degree.
const ADJUSTMENT: f64 = 100_000.0;
const ANGLE_UNITS: f64 = 60_000.0;

/// The label of a node that names none.
const PLAIN_LABEL: &str = "node1";

/// One shape to write.
struct Drawn {
    node: usize,
    frame: Frame,
    preset: Option<String>,
    rotation: f64,
    geometry_hidden: bool,
    /// The node whose text the shape shows, where it is another's.
    words: Option<Words>,
}

/// Text a shape takes from a hidden shape laid over it.
struct Words {
    node: usize,
    frame: Frame,
}

fn emu(points: f64) -> i64 {
    // Within a slide's few thousand points.
    (points * EMU_PER_POINT).round() as i64
}

/// Which way the arrow of a 2D connector points.
fn arrow(tree: &Tree, node: usize) -> &'static str {
    let algorithm = &tree.nodes[node].algorithm;
    let head = algorithm.parameter("endSty") != Some("noArr");
    let tail = algorithm.parameter("begSty") == Some("arr");
    match (tail, head) {
        (true, true) => "leftRightArrow",
        (false, false) => "rect",
        _ => "rightArrow",
    }
}

/// The hidden text shape laid over `under`, a shape that only fills its
/// place: the two present the same points and are drawn as one.
fn overlay(tree: &Tree, under: usize) -> Option<usize> {
    let node = &tree.nodes[under];
    if node.algorithm.kind != "sp" || node.shape.hide_geometry || node.text.is_empty() {
        return None;
    }
    let siblings = &tree.nodes[node.parent?].children;
    siblings.iter().copied().find(|&over| {
        let other = &tree.nodes[over];
        other.algorithm.kind == "tx" && other.shape.hide_geometry && other.text == node.text
    })
}

fn is_quarter_turn(degrees: f64) -> bool {
    (45.0..135.0).contains(&degrees.rem_euclid(180.0))
}

/// The box with its sides changed over about the same middle where `degrees`
/// is a quarter turn: a shape the layout turns so (`rot`) still covers the
/// box its constraints give, so its own box lies across it.
fn lying(frame: &Frame, degrees: f64) -> Frame {
    let mut out = frame.clone();
    if is_quarter_turn(degrees) {
        let (x, y) = frame.middle();
        (out.width, out.height) = (frame.height, frame.width);
        (out.x, out.y) = (x - out.width / 2.0, y - out.height / 2.0);
    }
    out
}

fn drawn(tree: &Tree, placed: Vec<Frame>) -> Vec<Drawn> {
    let overlays: HashMap<usize, usize> = (0..tree.nodes.len())
        .filter_map(|under| Some((overlay(tree, under)?, under)))
        .collect();
    let mut out = Vec::new();
    for (at, frame) in placed.iter().enumerate() {
        let node = &tree.nodes[at];
        let shape = &node.shape;
        // A node with no shape only holds others, and a connector's text is
        // drawn by the connector's own shape.
        let preset = match shape.preset.as_deref() {
            Some("conn") if frame.arc.is_some() => "circularArrow".to_owned(),
            Some("conn") if node.algorithm.kind == "conn" => arrow(tree, at).to_owned(),
            Some("conn") | None => continue,
            Some(other) => other.to_owned(),
        };
        // A hidden shape is there for its text alone, and one that only
        // fills its place has none to show.
        let empty = shape.hide_geometry && (node.text.is_empty() || node.algorithm.kind == "sp");
        let line = frame.line.is_some();
        if empty || overlays.contains_key(&at) {
            continue;
        }
        // A straight line may lie flat.
        let flat = preset == "line" && (frame.width > 0.0 || frame.height > 0.0);
        if !line && !flat && (frame.width <= 0.0 || frame.height <= 0.0) {
            continue;
        }
        let words = overlay(tree, at).map(|over| Words {
            node: over,
            frame: lying(&placed[over], tree.nodes[over].shape.rotation),
        });
        out.push(Drawn {
            node: at,
            rotation: (shape.rotation + frame.rotation).rem_euclid(360.0),
            preset: Some(preset),
            geometry_hidden: shape.hide_geometry,
            words,
            frame: lying(frame, shape.rotation),
        });
    }
    // Drawn in the layout's order, moved by `zOrderOff`.
    let mut order: Vec<(i64, Drawn)> = out
        .into_iter()
        .enumerate()
        .map(|(at, d)| {
            let moved = tree.nodes[d.node].shape.z_offset;
            (
                i64::try_from(at).unwrap_or(i64::MAX).saturating_add(moved),
                d,
            )
        })
        .collect();
    order.sort_by_key(|&(at, _)| at);
    order.into_iter().map(|(_, d)| d).collect()
}

/// The layout's adjustments as the preset's guides: angles in degrees and
/// other values as fractions.
fn adjustments(preset: &str, wanted: &[(usize, f64)], size: Size) -> Vec<(String, i64)> {
    if wanted.is_empty() {
        return Vec::new();
    }
    let geometry = Geometry::Preset(preset.to_owned());
    let none = Adjustments::default();
    let Ok(names) = adjustment_values(&geometry, &none) else {
        return Vec::new();
    };
    let angles: Vec<String> = outline(&geometry, size, &none)
        .map(|o| {
            o.handles
                .into_iter()
                .filter(|h| h.polar)
                .filter_map(|h| h.second.map(|a| a.adjustment))
                .collect()
        })
        .unwrap_or_default();
    wanted
        .iter()
        .filter_map(|&(place, value)| {
            let (name, _) = names.get(place.checked_sub(1)?)?;
            let units = if angles.contains(name) {
                ANGLE_UNITS
            } else {
                ADJUSTMENT
            };
            Some((name.clone(), (value * units).round() as i64))
        })
        .collect()
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

fn geometry_xml(tree: &Tree, one: &Drawn) -> String {
    if let Some(line) = &one.frame.line {
        let (wide, tall) = (emu(one.frame.width).max(0), emu(one.frame.height).max(0));
        let mut path = String::new();
        for (at, point) in line.points.iter().enumerate() {
            let command = if at == 0 { "moveTo" } else { "lnTo" };
            path += &format!(
                "<a:{command}><a:pt x=\"{}\" y=\"{}\"/></a:{command}>",
                emu(point.0),
                emu(point.1)
            );
        }
        return format!(
            "<a:custGeom><a:avLst/><a:rect l=\"0\" t=\"0\" r=\"r\" b=\"b\"/><a:pathLst>\
             <a:path w=\"{wide}\" h=\"{tall}\" fill=\"none\">{path}</a:path></a:pathLst></a:custGeom>"
        );
    }
    let preset = one.preset.as_deref().unwrap_or("rect");
    let guides: String = guides(tree, one)
        .iter()
        .map(|(name, value)| format!("<a:gd name=\"{name}\" fmla=\"val {value}\"/>"))
        .collect();
    format!(
        "<a:prstGeom prst=\"{}\"><a:avLst>{guides}</a:avLst></a:prstGeom>",
        escaped(preset)
    )
}

/// The adjustments the shape's preset takes: the algorithm's, or else the
/// layout's.
fn guides(tree: &Tree, one: &Drawn) -> Vec<(String, i64)> {
    if let Some(arc) = one.frame.arc {
        return arc
            .iter()
            .enumerate()
            .map(|(n, &value)| (format!("adj{}", n + 1), value))
            .collect();
    }
    if let Some(value) = one.frame.adjustment {
        return vec![("adj".to_owned(), value.round() as i64)];
    }
    let size = Size {
        width: one.frame.width,
        height: one.frame.height,
    };
    let preset = one.preset.as_deref().unwrap_or("rect");
    adjustments(preset, &tree.nodes[one.node].shape.adjustments, size)
}

/// The node whose text the shape shows.
fn text_node(one: &Drawn) -> usize {
    one.words.as_ref().map_or(one.node, |words| words.node)
}

/// The box text stands in, and how far the text is turned in it: the
/// preset's own box, or, for a turned shape, one about the same middle whose
/// sides follow the reading direction (`autoTxRot`).
fn text_frame(tree: &Tree, one: &Drawn) -> (Frame, f64) {
    let node = &tree.nodes[text_node(one)];
    let (frame, rotation) = match &one.words {
        Some(words) => (
            &words.frame,
            (node.shape.rotation + words.frame.rotation).rem_euclid(360.0),
        ),
        None => (&one.frame, one.rotation),
    };
    let (middle_x, middle_y) = frame.middle();
    if rotation != 0.0 {
        let (width, height) = if is_quarter_turn(rotation) {
            (frame.height, frame.width)
        } else {
            (frame.width, frame.height)
        };
        let turn = match node.algorithm.parameter("autoTxRot") {
            Some("none") => rotation,
            // Text that would be upside down is turned half round.
            Some("grav") if rotation > 90.0 && rotation < 270.0 => rotation - 180.0,
            Some("grav") => rotation,
            // Upright: a quarter turn still swaps the box's sides.
            _ => 0.0,
        };
        let upright = turn == 0.0;
        let (width, height) = if upright {
            (width, height)
        } else {
            (frame.width, frame.height)
        };
        let turned = Frame {
            x: middle_x - width / 2.0,
            y: middle_y - height / 2.0,
            width,
            height,
            ..Frame::default()
        };
        return (turned, turn);
    }
    let size = Size {
        width: frame.width,
        height: frame.height,
    };
    let preset = node.shape.preset.as_deref().unwrap_or("rect");
    let geometry = Geometry::Preset(preset.to_owned());
    // The preset's text box moves with its adjustments.
    let adjusted = if one.words.is_none() {
        guides(tree, one)
    } else {
        Vec::new()
    };
    let adjusted: Vec<(&str, i64)> = adjusted.iter().map(|(n, v)| (n.as_str(), *v)).collect();
    let found = match outline(&geometry, size, &Adjustments::values(&adjusted)) {
        Ok(found) if found.text_box.width > 0.0 && found.text_box.height > 0.0 => Frame {
            x: frame.x + found.text_box.x,
            y: frame.y + found.text_box.y,
            width: found.text_box.width,
            height: found.text_box.height,
            ..Frame::default()
        },
        _ => frame.clone(),
    };
    (found, 0.0)
}

fn transform(tag: &str, frame: &Frame, turned: &str) -> String {
    format!(
        "<{tag}{turned}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></{tag}>",
        emu(frame.x),
        emu(frame.y),
        emu(frame.width).max(0),
        emu(frame.height).max(0)
    )
}

fn shape_xml(diagram: &Diagram, tree: &Tree, one: &Drawn) -> String {
    let node = &tree.nodes[one.node];
    let id = node.presentation.map_or_else(
        || format!("{{00000000-0000-0000-0000-{:012}}}", one.node),
        |p| diagram.data.points[p].id.clone(),
    );
    let mut turned = String::new();
    if one.rotation != 0.0 {
        turned += &format!(" rot=\"{}\"", (one.rotation * ANGLE_UNITS).round() as i64);
    }
    if node.custom.flip_horizontal {
        turned += " flipH=\"1\"";
    }
    if node.custom.flip_vertical {
        turned += " flipV=\"1\"";
    }
    let body = if tree.nodes[text_node(one)].text.is_empty() {
        String::new()
    } else {
        format!(
            "<dsp:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\"><a:noAutofit/></a:bodyPr>\
             <a:lstStyle/></dsp:txBody>{}",
            {
                // The text's turn is written from the shape's, which it
                // turns with.
                let (frame, turn) = text_frame(tree, one);
                let from_shape = (turn - one.rotation).rem_euclid(360.0);
                let turned = if from_shape == 0.0 {
                    String::new()
                } else {
                    format!(" rot=\"{}\"", (from_shape * ANGLE_UNITS).round() as i64)
                };
                transform("dsp:txXfrm", &frame, &turned)
            }
        )
    };
    format!(
        "<dsp:sp modelId=\"{}\"><dsp:nvSpPr><dsp:cNvPr id=\"0\" name=\"{}\"/><dsp:cNvSpPr/></dsp:nvSpPr>\
         <dsp:spPr>{}{}</dsp:spPr><dsp:style/>{body}</dsp:sp>",
        escaped(&id),
        escaped(&node.name),
        transform("a:xfrm", &one.frame, &turned),
        geometry_xml(tree, one),
    )
}

/// Appends a copy of `node` of `from` to `parent`.
fn copy(
    out: &mut XmlDoc,
    parent: NodeId,
    from: &XmlDoc,
    node: NodeId,
) -> Result<NodeId, DiagramError> {
    let copied = out.import(from, node);
    let at = out.children(parent).count();
    out.insert(parent, at, copied)?;
    Ok(copied)
}

fn element(
    out: &mut XmlDoc,
    parent: NodeId,
    at: usize,
    local: &str,
) -> Result<NodeId, DiagramError> {
    let made = out.create_element(Name {
        namespace: Some(DRAWING_NS),
        prefix: "a",
        local,
    })?;
    out.insert(parent, at, made)?;
    Ok(made)
}

/// Fills, lines and styles the shape `shape`, from the user's own properties
/// where the presentation point holds them.
fn paint(
    out: &mut XmlDoc,
    shape: NodeId,
    diagram: &Diagram,
    tree: &Tree,
    one: &Drawn,
    place: (usize, usize),
) -> Result<(), DiagramError> {
    let node = &tree.nodes[one.node];
    let label = node.style_label.as_deref().unwrap_or(PLAIN_LABEL);
    let chosen = diagram
        .colours
        .as_ref()
        .map(|doc| (doc, style::colours(doc, label, place.0, place.1)));
    let properties = xml::child(out, shape, "spPr").ok_or(DiagramError::NotA("drawing"))?;
    let own = node
        .presentation
        .and_then(|p| diagram.data.points[p].properties);
    let data = &diagram.data.doc;
    let user = |names: &[&str]| {
        own.and_then(|o| {
            data.children(o)
                .find(|&c| names.contains(&xml::local(data, c)))
        })
    };
    let fills = ["noFill", "solidFill", "gradFill", "blipFill", "pattFill"];
    let line_shape = one.frame.line.is_some();
    if one.geometry_hidden || line_shape {
        element(out, properties, 2, "noFill")?;
    } else if let Some(fill) = user(&fills) {
        copy(out, properties, data, fill)?;
    } else if let Some((doc, colour)) = chosen.and_then(|(d, c)| Some((d, c.fill?))) {
        let at = out.children(properties).count();
        let fill = element(out, properties, at, "solidFill")?;
        copy(out, fill, doc, colour)?;
    } else {
        let at = out.children(properties).count();
        element(out, properties, at, "noFill")?;
    }
    let at = out.children(properties).count();
    if one.geometry_hidden {
        let line = element(out, properties, at, "ln")?;
        element(out, line, 0, "noFill")?;
    } else if let Some(line) = user(&["ln"]) {
        copy(out, properties, data, line)?;
    } else {
        let line = element(out, properties, at, "ln")?;
        // A connector drawn as a line takes its colour from the fill list
        // where the line list is empty.
        let colour = chosen.and_then(|(d, c)| Some((d, c.line.or(c.fill)?)));
        match colour {
            Some((doc, colour)) => {
                let fill = element(out, line, 0, "solidFill")?;
                copy(out, fill, doc, colour)?;
            }
            None => {
                element(out, line, 0, "noFill")?;
            }
        }
        if let Some(path) = &one.frame.line {
            let mut at = out.children(line).count();
            for (end, shown) in [
                ("headEnd", path.arrow_at_start),
                ("tailEnd", path.arrow_at_end),
            ] {
                if shown {
                    let made = element(out, line, at, end)?;
                    out.set_attr(
                        made,
                        Name {
                            namespace: None,
                            prefix: "",
                            local: "type",
                        },
                        "triangle",
                    )?;
                    at += 1;
                }
            }
        }
    }
    let target = xml::child(out, shape, "style").ok_or(DiagramError::NotA("drawing"))?;
    let quick = diagram
        .style
        .as_ref()
        .and_then(|doc| Some((doc, style::shape_style(doc, label)?)));
    let Some((doc, found)) = quick else {
        out.remove(target)?;
        return Ok(());
    };
    let parts: Vec<NodeId> = doc.children(found).collect();
    for part in parts {
        let copied = copy(out, target, doc, part)?;
        // The text takes the colour list's colour in the style's font.
        if xml::local(doc, part) == "fontRef" {
            if let Some((colours, colour)) = chosen.and_then(|(d, c)| Some((d, c.text?))) {
                let old: Vec<NodeId> = out.children(copied).collect();
                for child in old {
                    out.remove(child)?;
                }
                copy(out, copied, colours, colour)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn write(
    diagram: &Diagram,
    tree: &Tree,
    placer: &Placer<'_>,
    measure: &Measure<'_>,
) -> Result<Vec<u8>, DiagramError> {
    let shapes = drawn(tree, placer.placed());
    let xml: String = shapes
        .iter()
        .map(|one| shape_xml(diagram, tree, one))
        .collect();
    let part = format!(
        "<dsp:drawing xmlns:dsp=\"{DIAGRAM_DRAWING_NS}\" xmlns:a=\"{DRAWING_NS}\">\
         <dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id=\"0\" name=\"\"/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr>\
         <dsp:grpSpPr/>{xml}</dsp:spTree></dsp:drawing>"
    );
    let limits = Limits::default();
    let mut out = XmlDoc::parse(Arc::from(part.into_bytes()), &limits)?;
    let container = xml::child(&out, out.root(), "spTree").ok_or(DiagramError::NotA("drawing"))?;
    let elements: Vec<NodeId> = xml::children(&out, container, "sp").collect();

    // Each shape's place among those of its label.
    let label = |one: &Drawn| {
        tree.nodes[one.node]
            .style_label
            .clone()
            .unwrap_or_else(|| PLAIN_LABEL.to_owned())
    };
    let mut counts: HashMap<String, usize> = HashMap::new();
    let places: Vec<usize> = shapes
        .iter()
        .map(|one| {
            let count = counts.entry(label(one)).or_default();
            *count += 1;
            *count - 1
        })
        .collect();

    let mut texts = Vec::new();
    for ((one, &shape), &at) in shapes.iter().zip(&elements).zip(&places) {
        let count = counts.get(&label(one)).copied().unwrap_or(1);
        paint(&mut out, shape, diagram, tree, one, (at, count))?;
        let words = text_node(one);
        let node = &tree.nodes[words];
        if let Some(body) = xml::child(&out, shape, "txBody") {
            text::fill(&mut out, body, &diagram.data, node)?;
            let values = &placer.values[words];
            let (frame, _) = text_frame(tree, one);
            texts.push(TextBox {
                shape,
                node: words,
                width: frame.width,
                height: frame.height,
                largest: values.font,
                group: values.group,
                smallest: node
                    .rules
                    .iter()
                    .find(|r| r.kind == "primFontSz")
                    .and_then(|r| r.value),
            });
        }
    }
    text::fit(&mut out, &texts, &placer.values, measure)?;
    Ok(out.to_bytes())
}
