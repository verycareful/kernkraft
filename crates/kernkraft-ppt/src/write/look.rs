// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours, fills, lines and shadows (MS-ODRAW sections 2.2.2, 2.3.7, 2.3.8
//! and 2.3.13) as DrawingML.

use crate::drawing::Properties;
use crate::style::TextColour;

/// Property ids (MS-ODRAW section 2.3).
pub(crate) mod prop {
    pub const FILL_TYPE: u16 = 0x0180;
    pub const FILL_COLOUR: u16 = 0x0181;
    pub const FILL_OPACITY: u16 = 0x0182;
    pub const FILL_BACK_COLOUR: u16 = 0x0183;
    pub const FILL_BACK_OPACITY: u16 = 0x0184;
    pub const FILL_BLIP: u16 = 0x0186;
    pub const FILL_ANGLE: u16 = 0x018B;
    pub const FILL_FOCUS: u16 = 0x018C;
    pub const FILL_SHADE_COLOURS: u16 = 0x0197;
    pub const FILL_FLAGS: u16 = 0x01BF;
    pub const LINE_COLOUR: u16 = 0x01C0;
    pub const LINE_OPACITY: u16 = 0x01C1;
    pub const LINE_WIDTH: u16 = 0x01CB;
    pub const LINE_STYLE: u16 = 0x01CD;
    pub const LINE_DASHING: u16 = 0x01CE;
    pub const START_ARROW: u16 = 0x01D0;
    pub const END_ARROW: u16 = 0x01D1;
    pub const START_ARROW_WIDTH: u16 = 0x01D2;
    pub const START_ARROW_LENGTH: u16 = 0x01D3;
    pub const END_ARROW_WIDTH: u16 = 0x01D4;
    pub const END_ARROW_LENGTH: u16 = 0x01D5;
    pub const LINE_JOIN: u16 = 0x01D6;
    pub const LINE_FLAGS: u16 = 0x01FF;
    pub const SHADOW_COLOUR: u16 = 0x0201;
    pub const SHADOW_OPACITY: u16 = 0x0204;
    pub const SHADOW_OFFSET_X: u16 = 0x0205;
    pub const SHADOW_OFFSET_Y: u16 = 0x0206;
    pub const SHADOW_FLAGS: u16 = 0x023F;
}

/// Bits of the boolean properties.
const FILLED: u32 = 0x10;
const LINED: u32 = 0x08;
const SHADOWED: u32 = 0x02;

/// Opaque, as a 16.16 fraction.
const OPAQUE: u32 = 0x1_0000;
const FIXED_ONE: i64 = 0x1_0000;

/// Defaults of the properties (MS-ODRAW section 2.3).
const WHITE: u32 = 0x00FF_FFFF;
const BLACK: u32 = 0;
const SHADOW_GREY: u32 = 0x0080_8080;
const LINE_EMU: u32 = 9525;
const SHADOW_EMU: i32 = 25_400;

/// Flags of an OfficeArtCOLORREF.
const SCHEME_INDEX: u8 = 0x08;
const SYSTEM_INDEX: u8 = 0x10;

/// The names a text colour or a scheme colour takes, in the order of the
/// binary scheme: background, text, shadow, title, fill, accent, link,
/// followed link.
const SCHEME_NAMES: [&str; 8] = [
    "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "hlink", "folHlink",
];

/// A colour element, with its alpha where it is not opaque.
fn element(name: &str, value: &str, alpha: u32, modifiers: &str) -> String {
    let alpha = if alpha < OPAQUE {
        format!(
            "<a:alpha val=\"{}\"/>",
            u64::from(alpha) * 100_000 / u64::from(OPAQUE)
        )
    } else {
        String::new()
    };
    format!("<a:{name} val=\"{value}\">{modifiers}{alpha}</a:{name}>")
}

fn scheme(index: u8, alpha: u32, modifiers: &str) -> String {
    let name = SCHEME_NAMES
        .get(usize::from(index))
        .copied()
        .unwrap_or("tx1");
    element("schemeClr", name, alpha, modifiers)
}

fn rgb([r, g, b]: [u8; 3], alpha: u32, modifiers: &str) -> String {
    element(
        "srgbClr",
        &format!("{r:02X}{g:02X}{b:02X}"),
        alpha,
        modifiers,
    )
}

pub(crate) fn text_colour(colour: TextColour) -> String {
    match colour {
        TextColour::Scheme(i) => scheme(i, OPAQUE, ""),
        TextColour::Rgb(c) => rgb(c, OPAQUE, ""),
    }
}

/// An OfficeArtCOLORREF (MS-ODRAW section 2.2.2). A system index may stand
/// for another of the shape's colours, darkened or lightened.
pub(crate) fn colour(value: u32, alpha: u32, shape: &Properties) -> String {
    let [r, g, b, flags] = value.to_le_bytes();
    if flags & SCHEME_INDEX != 0 {
        return scheme(r, alpha, "");
    }
    if flags & SYSTEM_INDEX != 0 {
        // The low byte names a colour of the shape, the next an operation
        // and its amount (section 2.2.2).
        let base = match r {
            0xF0 | 0xF7 => shape.get(prop::FILL_COLOUR).unwrap_or(WHITE),
            0xF1 | 0xF2 => shape.get(prop::LINE_COLOUR).unwrap_or(BLACK),
            0xF3 => shape.get(prop::SHADOW_COLOUR).unwrap_or(SHADOW_GREY),
            0xF5 => shape.get(prop::FILL_BACK_COLOUR).unwrap_or(WHITE),
            _ => BLACK,
        };
        // A colour that stands for itself ends the chain.
        if base.to_le_bytes()[3] & SYSTEM_INDEX != 0 {
            return rgb([0, 0, 0], alpha, "");
        }
        let amount = u32::from(b) * 100_000 / 255;
        let modifiers = match g & 0x0F {
            0x01 => format!("<a:shade val=\"{amount}\"/>"),
            0x02 => format!("<a:tint val=\"{amount}\"/>"),
            _ => String::new(),
        };
        let [r, g, b, flags] = base.to_le_bytes();
        return if flags & SCHEME_INDEX != 0 {
            scheme(r, alpha, &modifiers)
        } else {
            rgb([r, g, b], alpha, &modifiers)
        };
    }
    rgb([r, g, b], alpha, "")
}

pub(crate) fn solid(colour: &str) -> String {
    format!("<a:solidFill>{colour}</a:solidFill>")
}

/// What a shape's picture or texture fill is drawn from: the relationship of
/// its picture, if one was carried.
pub(crate) type BlipFill<'a> = &'a dyn Fn(u32) -> Option<String>;

/// The fill of a shape whose properties are complete.
pub(crate) fn fill(p: &Properties, picture: BlipFill) -> String {
    if p.flag(prop::FILL_FLAGS, FILLED) == Some(false) {
        return "<a:noFill/>".to_owned();
    }
    let fore = colour(
        p.get(prop::FILL_COLOUR).unwrap_or(WHITE),
        p.get(prop::FILL_OPACITY).unwrap_or(OPAQUE),
        p,
    );
    let back = colour(
        p.get(prop::FILL_BACK_COLOUR).unwrap_or(WHITE),
        p.get(prop::FILL_BACK_OPACITY).unwrap_or(OPAQUE),
        p,
    );
    match p.get(prop::FILL_TYPE).unwrap_or(0) {
        // msofillSolid.
        0 => solid(&fore),
        // msofillPattern: the pattern's bitmap has no preset equal.
        1 => solid(&fore),
        // msofillTexture and msofillPicture.
        kind @ (2 | 3) => match p.get(prop::FILL_BLIP).and_then(picture) {
            Some(id) if kind == 2 => format!(
                "<a:blipFill rotWithShape=\"1\"><a:blip r:embed=\"{id}\"/>\
                 <a:tile tx=\"0\" ty=\"0\" sx=\"100000\" sy=\"100000\" flip=\"none\" algn=\"tl\"/></a:blipFill>"
            ),
            Some(id) => format!(
                "<a:blipFill rotWithShape=\"1\"><a:blip r:embed=\"{id}\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"
            ),
            None => solid(&fore),
        },
        // msofillShade and its variants.
        4..=8 => gradient(p, &fore, &back),
        // msofillBackground: the slide shows through.
        9 => "<a:noFill/>".to_owned(),
        _ => solid(&fore),
    }
}

/// A gradient between two colours, or through the stops given.
fn gradient(p: &Properties, fore: &str, back: &str) -> String {
    // `fillFocus` mirrors the ramp about a place from -100 to 100 percent.
    let focus = p.signed(prop::FILL_FOCUS).unwrap_or(0).clamp(-100, 100);
    let mut stops: Vec<(u32, String)> = shade_stops(p);
    if stops.is_empty() {
        let at = focus.unsigned_abs() * 1000;
        stops = if focus == 0 {
            vec![(0, fore.to_owned()), (100_000, back.to_owned())]
        } else if focus == 100 || focus == -100 {
            vec![(0, back.to_owned()), (100_000, fore.to_owned())]
        } else {
            let (edge, middle) = if focus > 0 {
                (fore, back)
            } else {
                (back, fore)
            };
            vec![
                (0, edge.to_owned()),
                (at, middle.to_owned()),
                (100_000, edge.to_owned()),
            ]
        };
    }
    stops.sort_by_key(|(at, _)| *at);
    let list: String = stops
        .iter()
        .map(|(at, c)| format!("<a:gs pos=\"{at}\">{c}</a:gs>"))
        .collect();
    let angle = i64::from(p.signed(prop::FILL_ANGLE).unwrap_or(0));
    // VML measures the ramp's angle against the vertical; DrawingML clockwise
    // from the horizontal.
    let degrees = (90 - angle / FIXED_ONE).rem_euclid(360);
    let path = if matches!(p.get(prop::FILL_TYPE), Some(5 | 6 | 8)) {
        "<a:path path=\"rect\"><a:fillToRect l=\"50000\" t=\"50000\" r=\"50000\" b=\"50000\"/></a:path>"
            .to_owned()
    } else {
        format!("<a:lin ang=\"{}\" scaled=\"0\"/>", degrees * 60_000)
    };
    format!("<a:gradFill rotWithShape=\"1\"><a:gsLst>{list}</a:gsLst>{path}</a:gradFill>")
}

/// The stops of `fillShadeColors`: an array of colour and 16.16 place
/// (MS-ODRAW sections 2.2.51 and 2.3.7.26).
fn shade_stops(p: &Properties) -> Vec<(u32, String)> {
    let Some(data) = p.data(prop::FILL_SHADE_COLOURS) else {
        return Vec::new();
    };
    let Some(count) = data.get(..2).map(|c| u16::from_le_bytes([c[0], c[1]])) else {
        return Vec::new();
    };
    data.get(6..)
        .unwrap_or_default()
        .as_chunks::<8>()
        .0
        .iter()
        .take(usize::from(count))
        .map(|e| {
            let value = u32::from_le_bytes([e[0], e[1], e[2], e[3]]);
            let place = u32::from_le_bytes([e[4], e[5], e[6], e[7]]).min(OPAQUE);
            let at = u64::from(place) * 100_000 / u64::from(OPAQUE);
            (
                u32::try_from(at).unwrap_or(100_000),
                colour(value, OPAQUE, p),
            )
        })
        .collect()
}

/// An arrow head's element, `headEnd` for the start and `tailEnd` for the
/// end (MS-ODRAW sections 2.3.8.20 to 2.3.8.25).
fn arrow(name: &str, p: &Properties, kind: u16, width: u16, length: u16) -> String {
    let shape = match p.get(kind).unwrap_or(0) {
        1 => "triangle",
        2 => "stealth",
        3 => "diamond",
        4 => "oval",
        5 => "arrow",
        _ => return format!("<a:{name}/>"),
    };
    let size = |id: u16| match p.get(id).unwrap_or(1) {
        0 => "sm",
        2 => "lg",
        _ => "med",
    };
    format!(
        "<a:{name} type=\"{shape}\" w=\"{}\" len=\"{}\"/>",
        size(width),
        size(length)
    )
}

/// The line of a shape whose properties are complete; `ends` where it has
/// ends to put arrows on.
pub(crate) fn line(p: &Properties, ends: bool) -> String {
    if p.flag(prop::LINE_FLAGS, LINED) == Some(false) {
        return "<a:ln><a:noFill/></a:ln>".to_owned();
    }
    let stroke = colour(
        p.get(prop::LINE_COLOUR).unwrap_or(BLACK),
        p.get(prop::LINE_OPACITY).unwrap_or(OPAQUE),
        p,
    );
    // msolineSimple and the compound lines.
    let compound = match p.get(prop::LINE_STYLE).unwrap_or(0) {
        1 => " cmpd=\"dbl\"",
        2 => " cmpd=\"thickThin\"",
        3 => " cmpd=\"thinThick\"",
        4 => " cmpd=\"tri\"",
        _ => "",
    };
    // `MSOLINEDASHING` (MS-ODRAW section 2.4.17).
    let dash = match p.get(prop::LINE_DASHING).unwrap_or(0) {
        1 => "sysDash",
        2 => "sysDot",
        3 => "sysDashDot",
        4 => "sysDashDotDot",
        5 => "dot",
        6 => "dash",
        7 => "lgDash",
        8 => "dashDot",
        9 => "lgDashDot",
        10 => "lgDashDotDot",
        _ => "solid",
    };
    let join = match p.get(prop::LINE_JOIN) {
        Some(0) => "<a:bevel/>",
        Some(1) => "<a:miter lim=\"800000\"/>",
        _ => "<a:round/>",
    };
    let heads = if ends {
        arrow(
            "headEnd",
            p,
            prop::START_ARROW,
            prop::START_ARROW_WIDTH,
            prop::START_ARROW_LENGTH,
        ) + &arrow(
            "tailEnd",
            p,
            prop::END_ARROW,
            prop::END_ARROW_WIDTH,
            prop::END_ARROW_LENGTH,
        )
    } else {
        String::new()
    };
    format!(
        "<a:ln w=\"{}\"{compound}>{}<a:prstDash val=\"{dash}\"/>{join}{heads}</a:ln>",
        p.get(prop::LINE_WIDTH).unwrap_or(LINE_EMU),
        solid(&stroke)
    )
}

/// The offset shadow of a shape that has one, as an effect list.
pub(crate) fn shadow(p: &Properties) -> String {
    if p.flag(prop::SHADOW_FLAGS, SHADOWED) != Some(true) {
        return String::new();
    }
    let x = f64::from(p.signed(prop::SHADOW_OFFSET_X).unwrap_or(SHADOW_EMU));
    let y = f64::from(p.signed(prop::SHADOW_OFFSET_Y).unwrap_or(SHADOW_EMU));
    let distance = x.hypot(y).round();
    // Clockwise from the positive x axis, in sixtieths of a thousandth of a
    // degree (`ST_PositiveFixedAngle`).
    let direction = (y.atan2(x).to_degrees().rem_euclid(360.0) * 60_000.0).round();
    let c = colour(
        p.get(prop::SHADOW_COLOUR).unwrap_or(SHADOW_GREY),
        p.get(prop::SHADOW_OPACITY).unwrap_or(OPAQUE),
        p,
    );
    format!(
        "<a:effectLst><a:outerShdw dist=\"{distance}\" dir=\"{direction}\" algn=\"ctr\" rotWithShape=\"0\">{c}</a:outerShdw></a:effectLst>"
    )
}
