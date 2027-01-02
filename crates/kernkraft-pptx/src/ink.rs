// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Ink: the InkML a content part holds (MS-ODRAWXML 2.1.4; InkML 3.2.1 for
//! the trace values), read into strokes and written again.

use std::fmt::Write;

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::Rect;

use crate::PptxError;

pub(crate) const INKML: &str = "http://www.w3.org/2003/InkML";
/// The content type of an ink part (MS-ODRAWXML 2.1.4).
pub(crate) const INK_TYPE: &str = "application/inkml+xml";

/// Points to a centimetre: 72 to the inch, 2.54 cm to the inch.
const POINTS_PER_CM: f64 = 72.0 / 2.54;
/// The units to a centimetre Kern writes, as PowerPoint does.
const PER_CM: f64 = 1000.0;
/// The greatest force value Kern writes, as PowerPoint does.
const FORCE_MAX: f64 = 32767.0;
/// The greatest value of `transparency`, complete transparency.
const CLEAR: f64 = 255.0;
/// The width of a brush that names none, in points: half a millimetre.
const DEFAULT_WIDTH: f64 = 0.05 * POINTS_PER_CM;

/// One place of a stroke, in points.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(try_from = "Vec<f64>")]
pub struct InkPoint {
    pub x: f64,
    pub y: f64,
    /// From 0 to 1; `None` where the pen gave no force.
    pub pressure: Option<f64>,
}

impl TryFrom<Vec<f64>> for InkPoint {
    type Error = &'static str;

    /// `[x, y]`, or `[x, y, pressure]`.
    fn try_from(values: Vec<f64>) -> Result<InkPoint, Self::Error> {
        match *values {
            [x, y] => Ok(InkPoint {
                x,
                y,
                pressure: None,
            }),
            [x, y, pressure] => Ok(InkPoint {
                x,
                y,
                pressure: Some(pressure),
            }),
            _ => Err("a place of ink is [x, y] or [x, y, pressure]"),
        }
    }
}

/// One trace of an ink object, in slide points.
#[derive(Debug, Clone, PartialEq)]
pub struct InkStroke {
    pub points: Vec<InkPoint>,
    /// `RRGGBB`.
    pub colour: String,
    /// The pen's width in points.
    pub width: f64,
    pub highlighter: bool,
}

/// The ink of one object of a slide.
#[derive(Debug, Clone, PartialEq)]
pub struct InkObject {
    /// The object's shape id.
    pub shape: u32,
    pub strokes: Vec<InkStroke>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Brush {
    /// In points.
    pub width: f64,
    pub colour: [u8; 3],
    pub highlighter: bool,
    /// The share of the ink that shows what is behind it, 0 to 1.
    pub transparency: f64,
    pub pressure: bool,
}

/// One trace as the file holds it: each sample with every channel, so that a
/// part of it can be written back as it was.
#[derive(Debug, Clone)]
pub(crate) struct Trace {
    pub node: NodeId,
    pub samples: Vec<Vec<f64>>,
    pub x: usize,
    pub y: usize,
    pub force: Option<usize>,
    pub force_max: f64,
    /// Points to one unit of the X and of the Y channel.
    pub unit: (f64, f64),
    /// Whether each channel holds whole numbers.
    pub whole: Vec<bool>,
    pub brush: Brush,
}

impl Trace {
    /// The place of a sample, in points of the ink's own space.
    pub fn place(&self, sample: &[f64]) -> (f64, f64) {
        (
            sample.get(self.x).copied().unwrap_or(0.0) * self.unit.0,
            sample.get(self.y).copied().unwrap_or(0.0) * self.unit.1,
        )
    }

    /// The force of a sample, 0 to 1.
    pub fn pressure(&self, sample: &[f64]) -> Option<f64> {
        let value = *sample.get(self.force?)?;
        Some((value / self.force_max).clamp(0.0, 1.0))
    }
}

fn bad(why: &str) -> PptxError {
    PptxError::BadValue(format!("ink: {why}"))
}

fn local(doc: &XmlDoc, node: NodeId) -> &str {
    doc.name(node).local
}

fn attr<'a>(doc: &'a XmlDoc, node: NodeId, name: &str) -> Option<&'a str> {
    doc.attr(node, None, name)
}

/// The `xml:id` of an element.
fn id_of(doc: &XmlDoc, node: NodeId) -> Option<&str> {
    doc.attr(node, Some("http://www.w3.org/XML/1998/namespace"), "id")
}

/// Every element of the document, in order.
fn elements(doc: &XmlDoc) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut open = vec![doc.root()];
    while let Some(node) = open.pop() {
        out.push(node);
        let children: Vec<NodeId> = doc.children(node).collect();
        open.extend(children.into_iter().rev());
    }
    out
}

fn descendant(doc: &XmlDoc, of: NodeId, name: &str) -> Option<NodeId> {
    let mut open: Vec<NodeId> = doc.children(of).collect();
    while let Some(node) = open.pop() {
        if local(doc, node) == name {
            return Some(node);
        }
        open.extend(doc.children(node));
    }
    None
}

fn referred(doc: &XmlDoc, all: &[NodeId], name: &str, reference: &str) -> Option<NodeId> {
    let wanted = reference.strip_prefix('#').unwrap_or(reference);
    all.iter()
        .copied()
        .find(|&n| local(doc, n) == name && id_of(doc, n) == Some(wanted))
}

/// Points to one unit of a length written in `units`.
fn points_per(units: &str) -> Option<f64> {
    Some(match units {
        "cm" => POINTS_PER_CM,
        "mm" => POINTS_PER_CM / 10.0,
        "m" => POINTS_PER_CM * 100.0,
        "in" => 72.0,
        "pt" => 1.0,
        "pc" => 12.0,
        _ => return None,
    })
}

struct Channel {
    name: String,
    units: Option<String>,
    max: Option<f64>,
    whole: bool,
    resolution: f64,
}

fn channels(doc: &XmlDoc, all: &[NodeId], context: Option<NodeId>) -> Vec<Channel> {
    let mut source = context;
    if let Some(context) = context {
        if let Some(reference) = attr(doc, context, "inkSourceRef") {
            source = referred(doc, all, "inkSource", reference);
        }
    }
    let format = source.and_then(|s| descendant(doc, s, "traceFormat"));
    let properties = source.and_then(|s| descendant(doc, s, "channelProperties"));
    let resolution = |name: &str| {
        properties
            .into_iter()
            .flat_map(|p| doc.children(p))
            .find(|&c| {
                attr(doc, c, "channel") == Some(name) && attr(doc, c, "name") == Some("resolution")
            })
            .and_then(|c| attr(doc, c, "value")?.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
    };
    let listed: Vec<Channel> = format
        .into_iter()
        .flat_map(|f| doc.children(f))
        .filter(|&c| local(doc, c) == "channel")
        .filter_map(|c| {
            let name = attr(doc, c, "name")?.to_owned();
            Some(Channel {
                resolution: resolution(&name).unwrap_or(1.0),
                units: attr(doc, c, "units").map(str::to_owned),
                max: attr(doc, c, "max").and_then(|m| m.parse().ok()),
                whole: attr(doc, c, "type").is_none_or(|t| t == "integer"),
                name,
            })
        })
        .collect();
    if !listed.is_empty() {
        return listed;
    }
    // The default trace format of InkML 4.5: X and Y alone.
    ["X", "Y"]
        .into_iter()
        .map(|name| Channel {
            name: name.to_owned(),
            units: None,
            max: None,
            whole: false,
            resolution: 1.0,
        })
        .collect()
}

fn hex(text: &str) -> Option<[u8; 3]> {
    let text = text.strip_prefix('#').unwrap_or(text);
    if text.len() != 6 || !text.is_ascii() {
        return None;
    }
    let pair = |at: usize| u8::from_str_radix(&text[at..at + 2], 16).ok();
    Some([pair(0)?, pair(2)?, pair(4)?])
}

fn brush(doc: &XmlDoc, node: Option<NodeId>) -> Brush {
    let mut brush = Brush {
        width: DEFAULT_WIDTH,
        colour: [0; 3],
        highlighter: false,
        transparency: 0.0,
        pressure: true,
    };
    for property in node.into_iter().flat_map(|n| doc.children(n)) {
        let (Some(name), Some(value)) = (attr(doc, property, "name"), attr(doc, property, "value"))
        else {
            continue;
        };
        match name {
            "width" => {
                let unit = attr(doc, property, "units").unwrap_or("cm");
                if let (Some(points), Ok(value)) = (points_per(unit), value.parse::<f64>()) {
                    if value > 0.0 && value.is_finite() {
                        brush.width = value * points;
                    }
                }
            }
            "color" => brush.colour = hex(value).unwrap_or(brush.colour),
            "rasterOp" => brush.highlighter |= value == "maskPen",
            "transparency" => {
                if let Ok(value) = value.parse::<f64>() {
                    brush.transparency = (value / CLEAR).clamp(0.0, 1.0);
                }
            }
            "ignorePressure" => brush.pressure = !(value == "1" || value == "true"),
            _ => {}
        }
    }
    brush
}

/// What a value of a channel is, and how it follows from the one before
/// (InkML 3.2.1).
#[derive(Clone, Copy, Default)]
struct State {
    prefix: u8,
    value: f64,
    velocity: f64,
}

impl State {
    fn take(&mut self, given: Option<f64>) -> f64 {
        let value = match self.prefix {
            b'\'' => {
                self.velocity = given.unwrap_or(self.velocity);
                self.value + self.velocity
            }
            b'"' => {
                self.velocity += given.unwrap_or(0.0);
                self.value + self.velocity
            }
            _ => {
                let value = given.unwrap_or(self.value);
                self.velocity = value - self.value;
                value
            }
        };
        self.value = value;
        value
    }
}

/// The samples of a trace's text.
/// The most channels a trace's points may have. InkML names under twenty
/// (position, force, tilt, colour and the like).
const MOST_CHANNELS: usize = 64;

fn samples(text: &str, count: usize) -> Result<Vec<Vec<f64>>, PptxError> {
    // Every point takes a value for every channel, so the memory is channels
    // times points while the file grows as their sum.
    if count > MOST_CHANNELS {
        return Err(bad("a trace format has too many channels"));
    }
    let mut states = vec![State::default(); count];
    let mut out: Vec<Vec<f64>> = Vec::new();
    for point in text.split(',') {
        if point.trim().is_empty() {
            continue;
        }
        let bytes = point.as_bytes();
        let mut at = 0;
        let mut channel = 0;
        let mut row = Vec::with_capacity(count);
        while at < bytes.len() {
            let byte = bytes[at];
            if byte.is_ascii_whitespace() {
                at += 1;
                continue;
            }
            let Some(state) = states.get_mut(channel) else {
                return Err(bad("a point has more values than there are channels"));
            };
            if matches!(byte, b'!' | b'\'' | b'"') {
                state.prefix = byte;
                at += 1;
                continue;
            }
            let given = match byte {
                b'*' | b'?' => {
                    at += 1;
                    None
                }
                b'T' | b'F' => {
                    at += 1;
                    Some(f64::from(u8::from(byte == b'T')))
                }
                _ => {
                    let start = at;
                    at += usize::from(byte == b'-' || byte == b'#');
                    let hexadecimal = byte == b'#';
                    while bytes.get(at).is_some_and(|b| {
                        b.is_ascii_digit() || *b == b'.' || (hexadecimal && b.is_ascii_hexdigit())
                    }) {
                        at += 1;
                    }
                    let token = &point[start..at];
                    let value = match token.strip_prefix('#') {
                        Some(digits) => u64::from_str_radix(digits, 16).ok().map(|v| v as f64),
                        None => token.parse::<f64>().ok(),
                    };
                    Some(
                        value
                            .filter(|v| v.is_finite())
                            .ok_or_else(|| bad("a value is not a number"))?,
                    )
                }
            };
            row.push(state.take(given));
            channel += 1;
        }
        // A channel left off the end of a point keeps what it had.
        while row.len() < count {
            let state = &mut states[row.len()];
            row.push(state.value);
        }
        out.push(row);
    }
    Ok(out)
}

/// The nearest of `node` and its ancestors within the document that names
/// `attribute`: a trace group gives its context and brush to its traces.
fn inherited<'a>(
    doc: &'a XmlDoc,
    parents: &[(NodeId, NodeId)],
    mut node: NodeId,
    attribute: &str,
) -> Option<&'a str> {
    loop {
        if let Some(found) = attr(doc, node, attribute) {
            return Some(found);
        }
        node = parents.iter().find(|p| p.0 == node)?.1;
    }
}

/// The traces of an ink document, those in groups among them.
pub(crate) fn read(doc: &XmlDoc) -> Result<Vec<Trace>, PptxError> {
    let root = doc.root();
    if local(doc, root) != "ink" || doc.name(root).namespace != Some(INKML) {
        return Err(bad("not InkML"));
    }
    let all = elements(doc);
    let parents: Vec<(NodeId, NodeId)> = all
        .iter()
        .flat_map(|&p| doc.children(p).map(move |c| (c, p)))
        .collect();
    let mut out = Vec::new();
    for &node in &all {
        if local(doc, node) != "trace" {
            continue;
        }
        let context = inherited(doc, &parents, node, "contextRef")
            .and_then(|r| referred(doc, &all, "context", r))
            .or_else(|| all.iter().copied().find(|&n| local(doc, n) == "context"));
        let found = channels(doc, &all, context);
        let position = |name: &str| found.iter().position(|c| c.name == name);
        let (Some(x), Some(y)) = (position("X"), position("Y")) else {
            return Err(bad("a trace has no X or Y channel"));
        };
        let force = position("F");
        let unit = |at: usize| {
            let channel = &found[at];
            let points = channel.units.as_deref().and_then(points_per);
            // A channel with no length unit counts in the units PowerPoint
            // writes.
            points.map_or(POINTS_PER_CM / PER_CM, |p| p / channel.resolution)
        };
        let brush_node = inherited(doc, &parents, node, "brushRef")
            .and_then(|r| referred(doc, &all, "brush", r));
        out.push(Trace {
            node,
            samples: samples(&doc.text(node), found.len())?,
            x,
            y,
            force,
            force_max: force
                .and_then(|f| found[f].max)
                .filter(|&m| m > 0.0)
                .unwrap_or(FORCE_MAX),
            unit: (unit(x), unit(y)),
            whole: found.iter().map(|c| c.whole).collect(),
            brush: brush(doc, brush_node),
        });
    }
    Ok(out)
}

/// The smallest box around every sample, and one unit more each way, which is
/// the box a content part's frame stands for, in points of the ink's space.
pub(crate) fn extent(traces: &[Trace]) -> Option<Rect> {
    let mut ends = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut unit = (0.0f64, 0.0f64);
    for trace in traces {
        unit = (unit.0.max(trace.unit.0), unit.1.max(trace.unit.1));
        for sample in &trace.samples {
            let (x, y) = trace.place(sample);
            ends = (ends.0.min(x), ends.1.min(y), ends.2.max(x), ends.3.max(y));
        }
    }
    (ends.0 <= ends.2).then_some(Rect {
        x: ends.0,
        y: ends.1,
        width: ends.2 - ends.0 + unit.0,
        height: ends.3 - ends.1 + unit.1,
    })
}

/// The samples of a trace as InkML writes them, each value explicit.
pub(crate) fn written(samples: &[Vec<f64>], whole: &[bool]) -> String {
    let mut out = String::new();
    for (at, sample) in samples.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        for (channel, value) in sample.iter().enumerate() {
            if channel > 0 {
                out.push(' ');
            }
            let value = if whole.get(channel) == Some(&false) {
                (value * 1000.0).round() / 1000.0
            } else {
                value.round()
            };
            // Writing to a string cannot fail.
            let _ = write!(out, "{value}");
        }
    }
    out
}

/// A new ink file of one stroke whose places are in points from the corner of
/// its frame, and the frame's size.
pub(crate) fn new_file(
    stroke: &[InkPoint],
    colour: &str,
    width: f64,
    highlighter: bool,
) -> Result<(Vec<u8>, (f64, f64)), PptxError> {
    let colour = hex(colour).ok_or_else(|| bad("a colour is RRGGBB"))?;
    if !(width.is_finite() && width > 0.0 && width <= MOST_WIDTH) {
        return Err(bad("a pen's width is above nothing and at most 100 pt"));
    }
    if stroke.is_empty() || stroke.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return Err(bad("a stroke needs places"));
    }
    let force = stroke.iter().any(|p| p.pressure.is_some());
    let unit = POINTS_PER_CM / PER_CM;
    let samples: Vec<Vec<f64>> = stroke
        .iter()
        .map(|p| {
            let mut sample = vec![(p.x / unit).round(), (p.y / unit).round()];
            if force {
                // A place with no force has that of the middle of the range.
                let pressure = p.pressure.unwrap_or(0.5).clamp(0.0, 1.0);
                sample.push((pressure * FORCE_MAX).round());
            }
            sample
        })
        .collect();
    let widest = |at: usize| samples.iter().map(|s| s[at]).fold(f64::MIN, f64::max);
    let size = ((widest(0) + 1.0) * unit, (widest(1) + 1.0) * unit);
    let force_channel = if force {
        format!("<inkml:channel name=\"F\" type=\"integer\" max=\"{FORCE_MAX}\" units=\"dev\"/>")
    } else {
        String::new()
    };
    let cm = width / POINTS_PER_CM;
    let property = |name: &str, value: &str| {
        format!("<inkml:brushProperty name=\"{name}\" value=\"{value}\"/>")
    };
    let mut brush = format!(
        "<inkml:brushProperty name=\"width\" value=\"{cm:.5}\" units=\"cm\"/>\
         <inkml:brushProperty name=\"height\" value=\"{cm:.5}\" units=\"cm\"/>"
    );
    brush += &property(
        "color",
        &format!("#{:02X}{:02X}{:02X}", colour[0], colour[1], colour[2]),
    );
    if highlighter {
        brush += &property("tip", "rectangle");
        brush += &property("rasterOp", "maskPen");
    }
    let resolution = |channel: &str| {
        format!(
            "<inkml:channelProperty channel=\"{channel}\" name=\"resolution\" value=\"{PER_CM}\" units=\"1/cm\"/>"
        )
    };
    let text = written(&samples, &[true; 3]);
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <inkml:ink xmlns:inkml=\"{INKML}\"><inkml:definitions>\
         <inkml:context xml:id=\"ctx0\"><inkml:inkSource xml:id=\"inkSrc0\"><inkml:traceFormat>\
         <inkml:channel name=\"X\" type=\"integer\" units=\"cm\"/>\
         <inkml:channel name=\"Y\" type=\"integer\" units=\"cm\"/>{force_channel}</inkml:traceFormat>\
         <inkml:channelProperties>{}{}</inkml:channelProperties></inkml:inkSource></inkml:context>\
         <inkml:brush xml:id=\"br0\">{brush}</inkml:brush></inkml:definitions>\
         <inkml:trace contextRef=\"#ctx0\" brushRef=\"#br0\">{text}</inkml:trace></inkml:ink>",
        resolution("X"),
        resolution("Y"),
    );
    Ok((xml.into_bytes(), size))
}

/// The widest pen Kern writes, in points; PowerPoint's widest highlighter is
/// well under it.
const MOST_WIDTH: f64 = 100.0;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::samples;

    #[test]
    fn a_trace_reads_its_prefixes() {
        // InkML 3.2.1: after `'` a value is a difference, after `"` a change
        // of the difference, and each stands until another prefix. A minus
        // sign starts a value of its own.
        let read = samples("10 20,'5'-5,5-5,\"1\"1,* *,!3!4", 2).unwrap();
        assert_eq!(
            read,
            [
                vec![10.0, 20.0],
                vec![15.0, 15.0],
                vec![20.0, 10.0],
                vec![26.0, 6.0],
                vec![32.0, 2.0],
                vec![3.0, 4.0],
            ]
        );
    }

    #[test]
    fn a_point_with_too_many_values_is_refused() {
        assert!(samples("1 2 3", 2).is_err());
    }
}
