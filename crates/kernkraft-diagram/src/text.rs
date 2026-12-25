// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The text of a diagram's shapes: the data points' paragraphs, levelled and
//! spaced as PowerPoint writes them, at the largest size that fits (the `tx`
//! algorithm, 21.4.7.1), the same for every shape a constraint holds equal.

use std::collections::HashMap;

use kernkraft_drawing::{read_text, set_text, StyleText, TextContext, TextSource};
use kernkraft_opc::{Name, NodeId, XmlDoc};
use kernkraft_scene::Rect;

use crate::data::DataModel;
use crate::expand::PresNode;
use crate::place::Values;
use crate::{xml, DiagramError, Measure};

const DRAWING_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const EMU_PER_POINT: f64 = 12_700.0;
/// The largest text size where the layout sets none, in points.
const LARGEST: f64 = 65.0;
/// The smallest where no rule sets one.
const SMALLEST: f64 = 5.0;
/// DrawingML's insets left and right, and above and below, in points
/// (21.1.2.1.1).
const INSETS: (f64, f64) = (7.2, 3.6);
/// Each level's bullet and its hanging indent, in EMU, as PowerPoint writes
/// them in diagrams.
const INDENT: i64 = 57_150;
/// Line spacing, and the space after a first-level and a lower paragraph, as
/// PowerPoint writes them in diagrams, in thousandths of a percent.
const LINE_SPACING: &str = "90000";
const AFTER_FIRST: &str = "35000";
const AFTER_LOWER: &str = "15000";

/// One shape's text to size.
pub(crate) struct TextBox {
    pub shape: NodeId,
    pub node: usize,
    pub width: f64,
    pub height: f64,
    pub largest: Option<f64>,
    pub group: Option<usize>,
    pub smallest: Option<f64>,
}

fn plain(local: &str) -> Name<'_> {
    Name {
        namespace: None,
        prefix: "",
        local,
    }
}

fn append(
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

fn set(out: &mut XmlDoc, node: NodeId, name: &str, value: &str) -> Result<(), DiagramError> {
    Ok(out.set_attr(node, plain(name), value)?)
}

/// Copies the paragraphs of `node`'s points into `body`, levelled by how deep
/// each point is below the shallowest.
pub(crate) fn fill(
    out: &mut XmlDoc,
    body: NodeId,
    data: &DataModel,
    node: &PresNode,
) -> Result<(), DiagramError> {
    let depths: Vec<usize> = node.text.iter().map(|&p| data.depth(p)).collect();
    let shallowest = depths.iter().copied().min().unwrap_or(0);
    let levels = depths.iter().any(|&d| d > shallowest);
    let algorithm = &node.algorithm;
    let bulleted_from = algorithm.number("stBulletLvl").map_or(2.0, |n| n.max(1.0));
    let align = if levels {
        algorithm.parameter("shpTxLTRAlignCh").unwrap_or("l")
    } else {
        algorithm.parameter("parTxLTRAlign").unwrap_or("ctr")
    };
    let align = match align {
        "l" => "l",
        "r" => "r",
        _ => "ctr",
    };
    for (&point, depth) in node.text.iter().zip(depths) {
        let level = depth - shallowest;
        let Some(text) = data.points[point].text else {
            continue;
        };
        for paragraph in xml::children(&data.doc, text, "p") {
            let copied = out.import(&data.doc, paragraph);
            let at = out.children(body).count();
            out.insert(body, at, copied)?;
            let properties = match xml::child(out, copied, "pPr") {
                Some(properties) => properties,
                None => append(out, copied, 0, "pPr")?,
            };
            if xml::attr(out, properties, "algn").is_none() {
                set(out, properties, "algn", align)?;
            }
            // A paragraph is bulleted from the level the layout names,
            // counted from 1.
            let bulleted = level as f64 + 1.0 >= bulleted_from;
            if level > 0 {
                set(out, properties, "lvl", &level.min(8).to_string())?;
            }
            if out.children(properties).next().is_some() {
                continue;
            }
            if bulleted {
                let step = i64::try_from(level.max(1)).unwrap_or(1);
                set(out, properties, "marL", &(INDENT * 2 * step).to_string())?;
                set(out, properties, "indent", &(-INDENT * 2).to_string())?;
            }
            let after = if level == 0 { AFTER_FIRST } else { AFTER_LOWER };
            for (at, (name, value)) in [("lnSpc", LINE_SPACING), ("spcBef", "0"), ("spcAft", after)]
                .into_iter()
                .enumerate()
            {
                let spacing = append(out, properties, at, name)?;
                let percent = append(out, spacing, 0, "spcPct")?;
                set(out, percent, "val", value)?;
            }
            if bulleted {
                let bullet = append(out, properties, 3, "buChar")?;
                set(out, bullet, "char", "\u{2022}")?;
            } else {
                append(out, properties, 3, "buNone")?;
            }
        }
    }
    let properties = xml::child(out, body, "bodyPr").ok_or(DiagramError::NotA("drawing"))?;
    let anchor = if levels {
        algorithm.parameter("txAnchorVertCh").unwrap_or("t")
    } else {
        algorithm.parameter("txAnchorVert").unwrap_or("mid")
    };
    let anchor = match anchor {
        "t" => "t",
        "b" => "b",
        _ => "ctr",
    };
    set(out, properties, "anchor", anchor)
}

/// The run properties of `body` that take the fitted size: those the user
/// gave none.
fn unsized_runs(out: &mut XmlDoc, body: NodeId) -> Result<Vec<NodeId>, DiagramError> {
    let mut found = Vec::new();
    let paragraphs: Vec<NodeId> = xml::children(out, body, "p").collect();
    for paragraph in paragraphs {
        let parts: Vec<NodeId> = out.children(paragraph).collect();
        for part in parts {
            let run = match xml::local(out, part) {
                "r" | "fld" => match xml::child(out, part, "rPr") {
                    Some(properties) => properties,
                    None => append(out, part, 0, "rPr")?,
                },
                "endParaRPr" => part,
                _ => continue,
            };
            if xml::attr(out, run, "sz").is_none() {
                found.push(run);
            }
        }
    }
    Ok(found)
}

/// The insets left and right, and above and below, at a text size.
fn insets(values: &Values, size: f64) -> [f64; 4] {
    let one = |name: &str, otherwise: f64| {
        values
            .margins
            .get(name)
            .map(|share| share * size)
            .or_else(|| values.get(name))
            .unwrap_or(otherwise)
    };
    [
        one("lMarg", INSETS.0),
        one("tMarg", INSETS.1),
        one("rMarg", INSETS.0),
        one("bMarg", INSETS.1),
    ]
}

fn apply(
    out: &mut XmlDoc,
    body: NodeId,
    runs: &[NodeId],
    values: &Values,
    size: u32,
) -> Result<(), DiagramError> {
    for &run in runs {
        set(out, run, "sz", &(size * 100).to_string())?;
    }
    let properties = xml::child(out, body, "bodyPr").ok_or(DiagramError::NotA("drawing"))?;
    let values = insets(values, f64::from(size));
    for (name, value) in ["lIns", "tIns", "rIns", "bIns"].into_iter().zip(values) {
        // Within a slide's few thousand points.
        let emu = (value.max(0.0) * EMU_PER_POINT).round() as i64;
        set(out, properties, name, &emu.to_string())?;
    }
    Ok(())
}

/// Whether the text of `body` as sized stands in the box, no word broken.
fn fits(
    out: &XmlDoc,
    body: NodeId,
    one: &TextBox,
    values: &Values,
    size: u32,
    measure: &Measure<'_>,
) -> Result<bool, DiagramError> {
    let style = StyleText {
        typeface: Some("+mn-lt".to_owned()),
        ..StyleText::default()
    };
    let text = read_text(
        &TextSource {
            doc: out,
            body,
            inherited: &[],
            style: &style,
        },
        &TextContext {
            theme: measure.theme,
            fonts: measure.fonts,
            fields: &|_| None,
            pictures: &|_| None,
        },
    )?;
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        width: one.width,
        height: one.height,
    };
    let layout = set_text(&text, rect, measure.fonts)?;
    let [_, top, _, bottom] = insets(values, f64::from(size));
    if layout.height > one.height - top - bottom + 0.5 {
        return Ok(false);
    }
    let broken = layout.lines.windows(2).any(|pair| {
        let (line, next) = (&pair[0], &pair[1]);
        if line.paragraph != next.paragraph {
            return false;
        }
        let Some(words) = layout.texts.get(line.paragraph) else {
            return false;
        };
        let held = words.get(..line.range.end).unwrap_or_default();
        let rest = words.get(line.range.end..).unwrap_or_default();
        !(held.ends_with(|c: char| c.is_whitespace() || c == '-')
            || rest.starts_with(char::is_whitespace))
    });
    Ok(!broken)
}

/// Sets each shape's text at the largest whole size that fits it, and no
/// larger than another of its group takes.
pub(crate) fn fit(
    out: &mut XmlDoc,
    boxes: &[TextBox],
    values: &[Values],
    measure: &Measure<'_>,
) -> Result<(), DiagramError> {
    let mut sizes = Vec::with_capacity(boxes.len());
    let mut shared: HashMap<usize, u32> = HashMap::new();
    for one in boxes {
        let body = xml::child(out, one.shape, "txBody").ok_or(DiagramError::NotA("drawing"))?;
        let runs = unsized_runs(out, body)?;
        let held = &values[one.node];
        // Sizes are whole points from 1 to 400 (20.1.10.72).
        let whole = |v: f64| v.clamp(1.0, 400.0).round() as u32;
        let smallest = whole(one.smallest.unwrap_or(SMALLEST));
        let largest = whole(one.largest.unwrap_or(LARGEST)).max(smallest);
        let (mut low, mut high) = (smallest, largest);
        while low < high {
            let middle = (low + high).div_ceil(2);
            apply(out, body, &runs, held, middle)?;
            if fits(out, body, one, held, middle, measure)? {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        if let Some(group) = one.group {
            let size = shared.entry(group).or_insert(low);
            *size = (*size).min(low);
        }
        sizes.push((body, runs, low));
    }
    for (one, (body, runs, own)) in boxes.iter().zip(sizes) {
        let size = one
            .group
            .and_then(|g| shared.get(&g).copied())
            .unwrap_or(own);
        apply(out, body, &runs, &values[one.node], size)?;
    }
    Ok(())
}
