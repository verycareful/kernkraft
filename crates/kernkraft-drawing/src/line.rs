// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Lines (ECMA-376 Part 1, 20.1.2.2.24 and 20.1.8): read from `ln` elements,
//! completed by the style they refer to, and turned into stroke steps.

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{
    BlendMode, Cap, Compound, Dash, EndKind, EndSize, Join, LineEnd, Path, Step, Stroke,
};

use crate::fill::{paint, Fill};
use crate::frame::Surroundings;
use crate::xml;
use crate::DrawingError;

/// The width of a line that nothing gives one: PowerPoint's hairline of three
/// quarters of a point. The specification's default of 0 (20.1.2.2.24) would
/// leave a coloured line unseen.
const HAIRLINE: f64 = 0.75;

/// What one end of a line says about its shape. Each part that is absent is
/// left to the style.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EndStyle {
    /// `Some(None)` takes an end away.
    pub kind: Option<Option<EndKind>>,
    pub width: Option<EndSize>,
    pub length: Option<EndSize>,
}

impl EndStyle {
    fn read(doc: &XmlDoc, node: NodeId) -> Result<EndStyle, DrawingError> {
        let size = |name| {
            xml::optional(doc, node, name, |v| {
                Some(match v {
                    "sm" => EndSize::Small,
                    "med" => EndSize::Medium,
                    "lg" => EndSize::Large,
                    _ => return None,
                })
            })
        };
        let kind = xml::optional(doc, node, "type", |v| {
            Some(match v {
                "none" => None,
                "triangle" => Some(EndKind::Triangle),
                "stealth" => Some(EndKind::Stealth),
                "diamond" => Some(EndKind::Diamond),
                "oval" => Some(EndKind::Oval),
                "arrow" => Some(EndKind::Arrow),
                _ => return None,
            })
        })?;
        Ok(EndStyle {
            kind,
            width: size("w")?,
            length: size("len")?,
        })
    }

    fn over(self, base: EndStyle) -> EndStyle {
        EndStyle {
            kind: self.kind.or(base.kind),
            width: self.width.or(base.width),
            length: self.length.or(base.length),
        }
    }

    fn end(self) -> Option<LineEnd> {
        Some(LineEnd {
            kind: self.kind.flatten()?,
            width: self.width.unwrap_or_default(),
            length: self.length.unwrap_or_default(),
        })
    }
}

/// What an `ln` element says about a line. Each part that is absent is left
/// to the style.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    /// Points.
    pub width: Option<f64>,
    pub cap: Option<Cap>,
    pub compound: Option<Compound>,
    /// Whether the line lies inside the outline instead of on it.
    pub inset: Option<bool>,
    pub fill: Option<Fill>,
    pub dash: Option<Dash>,
    pub join: Option<Join>,
    pub head: EndStyle,
    pub tail: EndStyle,
}

impl Line {
    pub fn read(doc: &XmlDoc, node: NodeId) -> Result<Line, DrawingError> {
        let cap = xml::optional(doc, node, "cap", |v| {
            Some(match v {
                "flat" => Cap::Flat,
                "rnd" => Cap::Round,
                "sq" => Cap::Square,
                _ => return None,
            })
        })?;
        let compound = xml::optional(doc, node, "cmpd", |v| {
            Some(match v {
                "sng" => Compound::Single,
                "dbl" => Compound::Double,
                "thickThin" => Compound::ThickThin,
                "thinThick" => Compound::ThinThick,
                "tri" => Compound::Triple,
                _ => return None,
            })
        })?;
        let mut line = Line {
            width: xml::optional(doc, node, "w", xml::points)?,
            cap,
            compound,
            inset: xml::optional(doc, node, "algn", |v| match v {
                "ctr" => Some(false),
                "in" => Some(true),
                _ => None,
            })?,
            fill: Fill::inside(doc, node)?,
            ..Line::default()
        };
        for part in xml::elements(doc, node) {
            match xml::local(doc, part) {
                "prstDash" => line.dash = Some(xml::needed(doc, part, "val", preset_dash)?),
                "custDash" => line.dash = Some(custom_dash(doc, part)?),
                "round" => line.join = Some(Join::Round),
                "bevel" => line.join = Some(Join::Bevel),
                "miter" => {
                    // The limit is a share of the line's width; 800% is what
                    // PowerPoint writes.
                    let limit = xml::optional(doc, part, "lim", xml::percent)?.unwrap_or(8.0);
                    line.join = Some(Join::Miter { limit });
                }
                "headEnd" => line.head = EndStyle::read(doc, part)?,
                "tailEnd" => line.tail = EndStyle::read(doc, part)?,
                _ => {}
            }
        }
        Ok(line)
    }

    /// This line, with what it leaves unsaid taken from `base`.
    pub fn over(&self, base: &Line) -> Line {
        Line {
            width: self.width.or(base.width),
            cap: self.cap.or(base.cap),
            compound: self.compound.or(base.compound),
            inset: self.inset.or(base.inset),
            fill: self.fill.clone().or_else(|| base.fill.clone()),
            dash: self.dash.clone().or_else(|| base.dash.clone()),
            join: self.join.or(base.join),
            head: self.head.over(base.head),
            tail: self.tail.over(base.tail),
        }
    }

    /// The shape of the line. An absent cap is square (20.1.2.2.24).
    pub fn stroke(&self) -> Stroke {
        Stroke {
            width: self.width.filter(|&w| w > 0.0).unwrap_or(HAIRLINE),
            cap: self.cap.unwrap_or(Cap::Square),
            join: self.join.unwrap_or_default(),
            dash: self.dash.clone().unwrap_or_default(),
            compound: self.compound.unwrap_or_default(),
            head: self.head.end(),
            tail: self.tail.end(),
        }
    }
}

fn preset_dash(name: &str) -> Option<Dash> {
    Some(match name {
        "solid" => Dash::Solid,
        "dot" => Dash::Dot,
        "dash" => Dash::Dash,
        "lgDash" => Dash::LargeDash,
        "dashDot" => Dash::DashDot,
        "lgDashDot" => Dash::LargeDashDot,
        "lgDashDotDot" => Dash::LargeDashDotDot,
        "sysDash" => Dash::SystemDash,
        "sysDot" => Dash::SystemDot,
        "sysDashDot" => Dash::SystemDashDot,
        "sysDashDotDot" => Dash::SystemDashDotDot,
        _ => return None,
    })
}

/// Lines and gaps as shares of the line's width (20.1.8.22).
fn custom_dash(doc: &XmlDoc, node: NodeId) -> Result<Dash, DrawingError> {
    let mut pairs = Vec::new();
    for stop in xml::elements(doc, node) {
        pairs.push((
            xml::needed(doc, stop, "d", xml::percent)?,
            xml::needed(doc, stop, "sp", xml::percent)?,
        ));
    }
    Ok(Dash::Custom(pairs))
}

/// The step that draws `line` along `path`, or `None` where the line has no
/// fill to show.
pub fn line_step(
    line: &Line,
    path: Path,
    around: &Surroundings<'_>,
) -> Result<Option<Step>, DrawingError> {
    let Some(fill) = &line.fill else {
        return Ok(None);
    };
    let Some(paint) = paint(fill, &path, around)? else {
        return Ok(None);
    };
    let mut stroke = line.stroke();
    if line.inset != Some(true) {
        return Ok(Some(Step::Stroke {
            path,
            paint,
            stroke,
        }));
    }
    // Twice as wide and cut to the outline, so that the inner half is left.
    stroke.width *= 2.0;
    Ok(Some(Step::Group {
        steps: vec![Step::Stroke {
            path: path.clone(),
            paint,
            stroke,
        }],
        opacity: 1.0,
        blend: BlendMode::Normal,
        clip: Some(path),
        effects: Vec::new(),
    }))
}
