// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A shape's outline: the preset its `MSOSPT` type (MS-ODRAW section
//! 2.4.24) stands for with its adjust values, or its own path (sections
//! 2.3.6 and 2.2.53).

use crate::drawing::Properties;

/// The coordinate space VML's preset shapes are drawn in, which their
/// adjust values are places in.
const SPACE: f64 = 21_600.0;

/// The adjust values, `adjustValue` to `adjust8Value`.
const ADJUST: u16 = 0x0147;
const ADJUSTS: u16 = 8;

/// The geometry properties (section 2.3.6).
const GEO_LEFT: u16 = 0x0140;
const GEO_TOP: u16 = 0x0141;
const GEO_RIGHT: u16 = 0x0142;
const GEO_BOTTOM: u16 = 0x0143;
const SHAPE_PATH: u16 = 0x0144;
const VERTICES: u16 = 0x0145;
const SEGMENTS: u16 = 0x0146;

/// DrawingML's preset for each `MSOSPT` type in order from 1; an empty name
/// is a type that has none (WordArt and hosted controls).
const PRESETS: [&str; 202] = [
    "rect",
    "roundRect",
    "ellipse",
    "diamond",
    "triangle",
    "rtTriangle",
    "parallelogram",
    "trapezoid",
    "hexagon",
    "octagon",
    "plus",
    "star5",
    "rightArrow",
    "rightArrow",
    "homePlate",
    "cube",
    "wedgeRoundRectCallout",
    "star16",
    "arc",
    "line",
    "plaque",
    "can",
    "donut",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "straightConnector1",
    "bentConnector2",
    "bentConnector3",
    "bentConnector4",
    "bentConnector5",
    "curvedConnector2",
    "curvedConnector3",
    "curvedConnector4",
    "curvedConnector5",
    "callout1",
    "callout2",
    "callout3",
    "accentCallout1",
    "accentCallout2",
    "accentCallout3",
    "borderCallout1",
    "borderCallout2",
    "borderCallout3",
    "accentBorderCallout1",
    "accentBorderCallout2",
    "accentBorderCallout3",
    "ribbon",
    "ribbon2",
    "chevron",
    "pentagon",
    "noSmoking",
    "star8",
    "star16",
    "star32",
    "wedgeRectCallout",
    "wedgeRoundRectCallout",
    "wedgeEllipseCallout",
    "wave",
    "foldedCorner",
    "leftArrow",
    "downArrow",
    "upArrow",
    "leftRightArrow",
    "upDownArrow",
    "irregularSeal1",
    "irregularSeal2",
    "lightningBolt",
    "heart",
    "rect",
    "quadArrow",
    "leftArrowCallout",
    "rightArrowCallout",
    "upArrowCallout",
    "downArrowCallout",
    "leftRightArrowCallout",
    "upDownArrowCallout",
    "quadArrowCallout",
    "bevel",
    "leftBracket",
    "rightBracket",
    "leftBrace",
    "rightBrace",
    "leftUpArrow",
    "bentUpArrow",
    "bentArrow",
    "star24",
    "stripedRightArrow",
    "notchedRightArrow",
    "blockArc",
    "smileyFace",
    "verticalScroll",
    "horizontalScroll",
    "circularArrow",
    "circularArrow",
    "uturnArrow",
    "curvedRightArrow",
    "curvedLeftArrow",
    "curvedUpArrow",
    "curvedDownArrow",
    "cloudCallout",
    "ellipseRibbon",
    "ellipseRibbon2",
    "flowChartProcess",
    "flowChartDecision",
    "flowChartInputOutput",
    "flowChartPredefinedProcess",
    "flowChartInternalStorage",
    "flowChartDocument",
    "flowChartMultidocument",
    "flowChartTerminator",
    "flowChartPreparation",
    "flowChartManualInput",
    "flowChartManualOperation",
    "flowChartConnector",
    "flowChartPunchedCard",
    "flowChartPunchedTape",
    "flowChartSummingJunction",
    "flowChartOr",
    "flowChartCollate",
    "flowChartSort",
    "flowChartExtract",
    "flowChartMerge",
    "flowChartOfflineStorage",
    "flowChartOnlineStorage",
    "flowChartMagneticTape",
    "flowChartMagneticDisk",
    "flowChartMagneticDrum",
    "flowChartDisplay",
    "flowChartDelay",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "flowChartAlternateProcess",
    "flowChartOffpageConnector",
    "callout1",
    "accentCallout1",
    "borderCallout1",
    "accentBorderCallout1",
    "leftRightUpArrow",
    "sun",
    "moon",
    "bracketPair",
    "bracePair",
    "star4",
    "doubleWave",
    "actionButtonBlank",
    "actionButtonHome",
    "actionButtonHelp",
    "actionButtonInformation",
    "actionButtonForwardNext",
    "actionButtonBackPrevious",
    "actionButtonEnd",
    "actionButtonBeginning",
    "actionButtonReturn",
    "actionButtonDocument",
    "actionButtonSound",
    "actionButtonMovie",
    "",
    "rect",
];

pub(crate) const PICTURE_FRAME: u16 = 75;
pub(crate) const TEXT_BOX: u16 = 202;
/// The first and last connector types, and the straight line.
const CONNECTORS: std::ops::RangeInclusive<u16> = 32..=40;
const LINE: u16 = 20;
/// VML's trapezoid is wide at the top, DrawingML's at the bottom.
const TRAPEZOID: u16 = 8;

/// Whether a type is a line or a connector, which takes arrow heads.
pub(crate) fn is_line(kind: u16) -> bool {
    kind == LINE || CONNECTORS.contains(&kind)
}

/// Whether a type's picture has to be turned upside down to look as it did.
pub(crate) fn upside_down(kind: u16) -> bool {
    kind == TRAPEZOID
}

fn preset_name(kind: u16) -> Option<&'static str> {
    let name = PRESETS.get(usize::from(kind).checked_sub(1)?)?;
    (!name.is_empty()).then_some(*name)
}

/// The outline of a shape `width` by `height`, and what of it could not be
/// carried.
pub(crate) fn geometry(
    kind: u16,
    p: &Properties,
    width: f64,
    height: f64,
    lost: &mut Vec<String>,
) -> String {
    if p.data(VERTICES).is_some() {
        if let Some(custom) = custom(p) {
            return custom;
        }
        lost.push("a shape's own outline that could not be read, drawn as a rectangle".to_owned());
    }
    let name = preset_name(kind).unwrap_or_else(|| {
        if kind != 0 {
            lost.push("a shape with no preset equal, drawn as a rectangle".to_owned());
        }
        "rect"
    });
    let guides: String = adjusts(kind, p, width, height, lost)
        .iter()
        .map(|(n, v)| format!("<a:gd name=\"{n}\" fmla=\"val {v}\"/>"))
        .collect();
    format!("<a:prstGeom prst=\"{name}\"><a:avLst>{guides}</a:avLst></a:prstGeom>")
}

/// The adjust guides of a preset, from the VML adjust values the shape sets.
/// VML places them in a 21600 space stretched to the shape; DrawingML mostly
/// measures them against the shorter side.
fn adjusts(
    kind: u16,
    p: &Properties,
    width: f64,
    height: f64,
    lost: &mut Vec<String>,
) -> Vec<(&'static str, i64)> {
    let value = |n: u16| p.signed(ADJUST + n).map(f64::from);
    if (0..ADJUSTS).all(|n| value(n).is_none()) {
        return Vec::new();
    }
    let short = width.min(height).max(1.0);
    // Parts of the space along each side, as a fraction of it, in the
    // hundred thousandths DrawingML writes.
    let of = |v: f64| (v / SPACE * 100_000.0).round() as i64;
    let across = |v: f64| (v / SPACE * width / short * 100_000.0).round() as i64;
    let down = |v: f64| (v / SPACE * height / short * 100_000.0).round() as i64;
    let first = value(0);
    let second = value(1);
    let pair = |a: Option<i64>, b: Option<i64>| {
        let mut out = Vec::new();
        if let Some(a) = a {
            out.push(("adj1", a));
        }
        if let Some(b) = b {
            out.push(("adj2", b));
        }
        out
    };
    let single = |v: Option<i64>| v.map(|v| vec![("adj", v)]).unwrap_or_default();
    match kind {
        // Round rectangle, octagon, plus, donut, bevel, plaque: parts of the
        // shorter side.
        2 | 10 | 11 | 21 | 23 | 84 => single(first.map(of)),
        // Isosceles triangle: where the apex lies across.
        5 => single(first.map(of)),
        // Parallelogram, trapezoid, hexagon: a part of the width.
        7..=9 => single(first.map(across)),
        // Cylinder and cube: a part of the height.
        16 | 22 => single(first.map(down)),
        // Home plate and chevron: where the point begins.
        15 | 55 => single(first.map(|v| across(SPACE - v))),
        // Folded corner: where the fold begins.
        65 => single(first.map(|v| of(SPACE - v))),
        // Brackets: the curve's height.
        85 | 86 => single(first.map(down)),
        // Braces: the curve's height and the tip's place.
        87 | 88 => pair(first.map(down), second.map(of)),
        // Right arrow: the head's start across, the shaft's top.
        13 => pair(
            second.map(|v| of(SPACE - 2.0 * v)),
            first.map(|v| across(SPACE - v)),
        ),
        // Left arrow: the head's end across, the shaft's top.
        66 => pair(second.map(|v| of(SPACE - 2.0 * v)), first.map(across)),
        // Up and down arrows: the head's end down, the shaft's left.
        68 => pair(second.map(|v| of(SPACE - 2.0 * v)), first.map(down)),
        67 => pair(
            second.map(|v| of(SPACE - 2.0 * v)),
            first.map(|v| down(SPACE - v)),
        ),
        // Left and right arrow: the head's end across, the shaft's top.
        69 => pair(second.map(|v| of(SPACE - 2.0 * v)), first.map(across)),
        // Wedge callouts: the tip's place from the centre.
        61..=63 => pair(
            first.map(|v| of(v - SPACE / 2.0)),
            second.map(|v| of(v - SPACE / 2.0)),
        ),
        _ => {
            lost.push("a shape's adjustments, drawn with the preset's own".to_owned());
            Vec::new()
        }
    }
}

/// An `IMsoArray` (MS-ODRAW section 2.2.51): its elements and their size.
fn array(data: &[u8]) -> Option<(usize, usize, &[u8])> {
    let count = usize::from(u16::from_le_bytes([*data.first()?, *data.get(1)?]));
    let size = u16::from_le_bytes([*data.get(4)?, *data.get(5)?]);
    let size = if size == 0xFFF0 { 4 } else { usize::from(size) };
    Some((count, size, data.get(6..)?))
}

fn points(data: &[u8]) -> Option<Vec<(i64, i64)>> {
    let (count, size, body) = array(data)?;
    let mut out = Vec::new();
    for n in 0..count {
        let e = body.get(n * size..(n + 1) * size)?;
        out.push(match size {
            4 => (
                i16::from_le_bytes([e[0], e[1]]).into(),
                i16::from_le_bytes([e[2], e[3]]).into(),
            ),
            8 => (
                i32::from_le_bytes([e[0], e[1], e[2], e[3]]).into(),
                i32::from_le_bytes([e[4], e[5], e[6], e[7]]).into(),
            ),
            _ => return None,
        });
    }
    Some(out)
}

/// `MSOPATHTYPE` (section 2.4.30).
mod segment {
    pub const LINE_TO: u16 = 0;
    pub const CURVE_TO: u16 = 1;
    pub const MOVE_TO: u16 = 2;
    pub const CLOSE: u16 = 3;
    pub const END: u16 = 4;
    pub const ESCAPE: u16 = 5;
}

/// The escape codes that leave a path unfilled or unstroked, and those that
/// only say how an editor moves its points (section 2.4.31). None of them
/// takes points.
const PATH_HINTS: std::ops::RangeInclusive<u16> = 0x0A..=0x14;

/// `shapePath` values (section 2.3.6.5) that draw curves, and that close.
const PATH_CLOSED: [u32; 2] = [1, 3];
const PATH_CURVES: [u32; 2] = [2, 3];

/// A path of the shape's own vertices.
fn custom(p: &Properties) -> Option<String> {
    let vertices = points(p.data(VERTICES)?)?;
    let left = i64::from(p.signed(GEO_LEFT).unwrap_or(0));
    let top = i64::from(p.signed(GEO_TOP).unwrap_or(0));
    let width = i64::from(p.signed(GEO_RIGHT).unwrap_or(21_600)) - left;
    let height = i64::from(p.signed(GEO_BOTTOM).unwrap_or(21_600)) - top;
    if width <= 0 || height <= 0 {
        return None;
    }
    let mut next = vertices.iter().map(|&(x, y)| (x - left, y - top));
    let point = |(x, y): (i64, i64)| format!("<a:pt x=\"{x}\" y=\"{y}\"/>");
    let mut path = String::new();
    let mut moved = false;
    match p.data(SEGMENTS) {
        Some(data) => {
            let (count, size, body) = array(data)?;
            if size != 2 {
                return None;
            }
            for n in 0..count {
                let e = body.get(n * 2..n * 2 + 2)?;
                let info = u16::from_le_bytes([e[0], e[1]]);
                let kind = info >> 13;
                let segments = info & 0x1FFF;
                match kind {
                    segment::MOVE_TO => {
                        path += &format!("<a:moveTo>{}</a:moveTo>", point(next.next()?));
                        moved = true;
                    }
                    segment::LINE_TO => {
                        for _ in 0..segments.max(1) {
                            path += &format!("<a:lnTo>{}</a:lnTo>", point(next.next()?));
                        }
                    }
                    segment::CURVE_TO => {
                        for _ in 0..segments.max(1) {
                            let three = [next.next()?, next.next()?, next.next()?];
                            path += &format!(
                                "<a:cubicBezTo>{}</a:cubicBezTo>",
                                three.map(point).concat()
                            );
                        }
                    }
                    segment::CLOSE => path += "<a:close/>",
                    segment::END => {}
                    // The other escapes draw arcs from points of their own,
                    // so a path with one is not read.
                    segment::ESCAPE if !PATH_HINTS.contains(&((info >> 8) & 0x1F)) => {
                        return None;
                    }
                    _ => {}
                }
            }
        }
        None => {
            let how = p.get(SHAPE_PATH).unwrap_or(1);
            path += &format!("<a:moveTo>{}</a:moveTo>", point(next.next()?));
            moved = true;
            let rest: Vec<(i64, i64)> = next.by_ref().collect();
            if PATH_CURVES.contains(&how) {
                for three in rest.as_chunks::<3>().0 {
                    path += &format!(
                        "<a:cubicBezTo>{}</a:cubicBezTo>",
                        three.iter().map(|&v| point(v)).collect::<String>()
                    );
                }
            } else {
                for &v in &rest {
                    path += &format!("<a:lnTo>{}</a:lnTo>", point(v));
                }
            }
            if PATH_CLOSED.contains(&how) {
                path += "<a:close/>";
            }
        }
    }
    if !moved {
        return None;
    }
    Some(format!(
        "<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l=\"0\" t=\"0\" r=\"r\" b=\"b\"/>\
         <a:pathLst><a:path w=\"{width}\" h=\"{height}\">{path}</a:path></a:pathLst></a:custGeom>"
    ))
}
