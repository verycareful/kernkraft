// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Fills, lines and effects as DrawingML writes them (ECMA-376 Part 1, 20.1.8
//! and 20.1.2).

use super::{emu, NewEffects, NewFill, ANGLE_UNITS};
use crate::edit::ColourChoice;
use crate::PptxError;

/// A share of one is this many of the thousandths of a percent the file holds
/// (20.1.10.41).
pub const WHOLE: f64 = 100_000.0;

/// The children of `spPr`, in their order (20.1.2.2.35).
pub const SHAPE_ORDER: &[&[&str]] = &[
    &["xfrm"],
    &["custGeom", "prstGeom"],
    &[
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
    ],
    &["ln"],
    &["effectLst", "effectDag"],
    &["scene3d"],
    &["sp3d"],
    &["extLst"],
];

/// The children of `ln`, in their order (20.1.2.2.24).
pub const LINE_ORDER: &[&[&str]] = &[
    &["noFill", "solidFill", "gradFill", "pattFill"],
    &["prstDash", "custDash"],
    &["round", "bevel", "miter"],
    &["headEnd"],
    &["tailEnd"],
    &["extLst"],
];

pub fn share(value: f64) -> Result<i64, PptxError> {
    if !(-1.0..=1.0).contains(&value) {
        return Err(PptxError::BadValue(format!("a share of {value}")));
    }
    Ok((value * WHOLE).round() as i64)
}

/// A name of one of the format's lists, which goes into the file as it is.
pub fn token(value: &str) -> Result<&str, PptxError> {
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(PptxError::BadValue(value.to_owned()));
    }
    Ok(value)
}

/// `ST_SchemeColorVal`: the names a theme colour goes by.
const SCHEME_COLOURS: [&str; 17] = [
    "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink", "phClr", "dk1", "lt1", "dk2", "lt2",
];

/// `ST_PresetPatternVal`.
const PATTERNS: [&str; 54] = [
    "pct5",
    "pct10",
    "pct20",
    "pct25",
    "pct30",
    "pct40",
    "pct50",
    "pct60",
    "pct70",
    "pct75",
    "pct80",
    "pct90",
    "horz",
    "vert",
    "ltHorz",
    "ltVert",
    "dkHorz",
    "dkVert",
    "narHorz",
    "narVert",
    "dashHorz",
    "dashVert",
    "cross",
    "dnDiag",
    "upDiag",
    "ltDnDiag",
    "ltUpDiag",
    "dkDnDiag",
    "dkUpDiag",
    "wdDnDiag",
    "wdUpDiag",
    "dashDnDiag",
    "dashUpDiag",
    "diagCross",
    "smCheck",
    "lgCheck",
    "smGrid",
    "lgGrid",
    "dotGrid",
    "smConfetti",
    "lgConfetti",
    "horzBrick",
    "diagBrick",
    "solidDmnd",
    "openDmnd",
    "dotDmnd",
    "plaid",
    "sphere",
    "weave",
    "divot",
    "shingle",
    "wave",
    "trellis",
    "zigZag",
];

fn listed<'a>(value: &'a str, list: &[&str]) -> Result<&'a str, PptxError> {
    if list.contains(&value) {
        Ok(value)
    } else {
        Err(PptxError::BadValue(value.to_owned()))
    }
}

pub fn colour(choice: &ColourChoice, transparency: f64) -> Result<String, PptxError> {
    if !(0.0..=1.0).contains(&transparency) {
        return Err(PptxError::BadValue(format!(
            "a transparency of {transparency}"
        )));
    }
    let (element, value) = match choice {
        ColourChoice::Rgb(rgb) if *rgb <= 0x00FF_FFFF => ("srgbClr", format!("{rgb:06X}")),
        ColourChoice::Rgb(rgb) => return Err(PptxError::BadValue(format!("colour {rgb:#x}"))),
        ColourChoice::Theme(name) => ("schemeClr", listed(name, &SCHEME_COLOURS)?.to_owned()),
    };
    let alpha = share(1.0 - transparency)?;
    Ok(if transparency == 0.0 {
        format!("<a:{element} val=\"{value}\"/>")
    } else {
        format!("<a:{element} val=\"{value}\"><a:alpha val=\"{alpha}\"/></a:{element}>")
    })
}

/// A fill of the picture that `embed` relates to, stretched over the shape or
/// tiled at its own size.
pub(in crate::edit) fn picture_fill(embed: &str, tile: bool) -> String {
    let laid = if tile {
        "<a:tile tx=\"0\" ty=\"0\" sx=\"100000\" sy=\"100000\" flip=\"none\" algn=\"tl\"/>"
    } else {
        "<a:stretch><a:fillRect/></a:stretch>"
    };
    format!("<a:blipFill rotWithShape=\"1\"><a:blip r:embed=\"{embed}\"/>{laid}</a:blipFill>")
}

/// The element of a fill, or none where the object is to say nothing.
pub fn fill(fill: &NewFill) -> Result<Option<String>, PptxError> {
    Ok(Some(match fill {
        NewFill::Inherited => return Ok(None),
        NewFill::None => "<a:noFill/>".to_owned(),
        NewFill::Solid {
            colour: choice,
            transparency,
        } => format!(
            "<a:solidFill>{}</a:solidFill>",
            colour(choice, *transparency)?
        ),
        NewFill::Gradient { stops, angle } => {
            if stops.len() < 2 || stops.iter().any(|s| !(0.0..=1.0).contains(&s.0)) {
                return Err(PptxError::BadValue("gradient stops".to_owned()));
            }
            let mut list = String::new();
            for (at, choice) in stops {
                list += &format!(
                    "<a:gs pos=\"{}\">{}</a:gs>",
                    share(*at)?,
                    colour(choice, 0.0)?
                );
            }
            let angle = (angle.rem_euclid(360.0) * ANGLE_UNITS).round() as i64;
            format!(
                "<a:gradFill rotWithShape=\"1\"><a:gsLst>{list}</a:gsLst>\
                 <a:lin ang=\"{angle}\" scaled=\"1\"/></a:gradFill>"
            )
        }
        NewFill::Pattern {
            preset,
            foreground,
            background,
        } => format!(
            "<a:pattFill prst=\"{}\"><a:fgClr>{}</a:fgClr><a:bgClr>{}</a:bgClr></a:pattFill>",
            listed(preset, &PATTERNS)?,
            colour(foreground, 0.0)?,
            colour(background, 0.0)?
        ),
    }))
}

/// The `effectLst` of these effects; one with none in it takes the theme's
/// effects away.
pub fn effects(effects: &NewEffects) -> Result<String, PptxError> {
    let length = |points: f64| {
        if points >= 0.0 {
            Ok(emu(points))
        } else {
            Err(PptxError::BadValue(format!("a length of {points}")))
        }
    };
    let mut list = String::new();
    if let Some(radius) = effects.blur {
        list += &format!("<a:blur rad=\"{}\" grow=\"1\"/>", length(radius)?);
    }
    if let Some((choice, radius)) = &effects.glow {
        list += &format!(
            "<a:glow rad=\"{}\">{}</a:glow>",
            length(*radius)?,
            colour(choice, 0.0)?
        );
    }
    if let Some(shadow) = &effects.shadow {
        list += &format!(
            "<a:outerShdw blurRad=\"{}\" dist=\"{}\" dir=\"{}\" algn=\"ctr\" rotWithShape=\"0\">{}</a:outerShdw>",
            length(shadow.blur)?,
            length(shadow.distance)?,
            (shadow.direction.rem_euclid(360.0) * ANGLE_UNITS).round() as i64,
            colour(&shadow.colour, shadow.transparency)?
        );
    }
    if effects.reflection {
        // PowerPoint's "tight reflection, touching".
        list += "<a:reflection blurRad=\"6350\" stA=\"52000\" endA=\"300\" endPos=\"35000\" \
                 dir=\"5400000\" sy=\"-100000\" algn=\"bl\" rotWithShape=\"0\"/>";
    }
    if let Some(radius) = effects.soft_edge {
        list += &format!("<a:softEdge rad=\"{}\"/>", length(radius)?);
    }
    Ok(format!("<a:effectLst>{list}</a:effectLst>"))
}
