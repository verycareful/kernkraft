// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Effects (`effectLst`, ECMA-376 Part 1, 20.1.8): read as a document writes
//! them, then laid on a shape's box.

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{BlendMode, Effect, Fade, Rect, Step, Transform};

use crate::colour::{Colour, Palette};
use crate::xml;
use crate::DrawingError;

/// How a copy of the shape is stretched and skewed, about the point of its
/// box that stays put (`algn`), as shares of the box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reshape {
    pub scale: (f64, f64),
    /// Degrees.
    pub skew: (f64, f64),
    pub anchor: (f64, f64),
}

/// One effect as a document writes it, before it is laid on a box. Lengths
/// are in points and angles in degrees clockwise.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectSpec {
    Blur {
        radius: f64,
    },
    Glow {
        radius: f64,
        colour: Colour,
    },
    InnerShadow {
        blur: f64,
        distance: f64,
        direction: f64,
        colour: Colour,
    },
    OuterShadow {
        blur: f64,
        distance: f64,
        direction: f64,
        colour: Colour,
        reshape: Reshape,
    },
    Reflection {
        blur: f64,
        distance: f64,
        direction: f64,
        reshape: Reshape,
        /// The direction the fade runs.
        fade_direction: f64,
        start_alpha: f64,
        start: f64,
        end_alpha: f64,
        end: f64,
    },
    SoftEdge {
        radius: f64,
    },
}

fn reshape(doc: &XmlDoc, node: NodeId) -> Result<Reshape, DrawingError> {
    let share =
        |name| Ok::<_, DrawingError>(xml::optional(doc, node, name, xml::percent)?.unwrap_or(1.0));
    let angle = |name| {
        Ok::<_, DrawingError>(xml::optional(doc, node, name, xml::angle)?.unwrap_or_default())
    };
    let anchor = xml::optional(doc, node, "algn", |name| {
        Some(match name {
            "tl" => (0.0, 0.0),
            "t" => (0.5, 0.0),
            "tr" => (1.0, 0.0),
            "l" => (0.0, 0.5),
            "ctr" => (0.5, 0.5),
            "r" => (1.0, 0.5),
            "bl" => (0.0, 1.0),
            "b" => (0.5, 1.0),
            "br" => (1.0, 1.0),
            _ => return None,
        })
    })?;
    Ok(Reshape {
        scale: (share("sx")?, share("sy")?),
        skew: (angle("kx")?, angle("ky")?),
        anchor: anchor.unwrap_or((0.5, 1.0)),
    })
}

fn effect(doc: &XmlDoc, node: NodeId) -> Result<Option<EffectSpec>, DrawingError> {
    let length = |name| {
        Ok::<_, DrawingError>(xml::optional(doc, node, name, xml::points)?.unwrap_or_default())
    };
    let angle = |name, otherwise| {
        Ok::<_, DrawingError>(xml::optional(doc, node, name, xml::angle)?.unwrap_or(otherwise))
    };
    let share = |name, otherwise| {
        Ok::<_, DrawingError>(xml::optional(doc, node, name, xml::percent)?.unwrap_or(otherwise))
    };
    Ok(Some(match xml::local(doc, node) {
        "blur" => EffectSpec::Blur {
            radius: length("rad")?,
        },
        "glow" => EffectSpec::Glow {
            radius: length("rad")?,
            colour: Colour::required_inside(doc, node)?,
        },
        "softEdge" => EffectSpec::SoftEdge {
            radius: length("rad")?,
        },
        "innerShdw" => EffectSpec::InnerShadow {
            blur: length("blurRad")?,
            distance: length("dist")?,
            direction: angle("dir", 0.0)?,
            colour: Colour::required_inside(doc, node)?,
        },
        "outerShdw" => EffectSpec::OuterShadow {
            blur: length("blurRad")?,
            distance: length("dist")?,
            direction: angle("dir", 0.0)?,
            colour: Colour::required_inside(doc, node)?,
            reshape: reshape(doc, node)?,
        },
        "reflection" => EffectSpec::Reflection {
            blur: length("blurRad")?,
            distance: length("dist")?,
            direction: angle("dir", 0.0)?,
            reshape: reshape(doc, node)?,
            fade_direction: angle("fadeDir", 90.0)?,
            start_alpha: share("stA", 1.0)?,
            start: share("stPos", 0.0)?,
            end_alpha: share("endA", 0.0)?,
            end: share("endPos", 1.0)?,
        },
        // `prstShdw` and `fillOverlay` are not drawn.
        _ => return Ok(None),
    }))
}

/// The effects of the `effectLst` inside `node`, or `None` where it has
/// none, which leaves the style's in force.
pub fn read_effects(doc: &XmlDoc, node: NodeId) -> Result<Option<Vec<EffectSpec>>, DrawingError> {
    let Some(list) = xml::child(doc, node, "effectLst") else {
        return Ok(None);
    };
    let mut effects = Vec::new();
    for element in xml::elements(doc, list) {
        effects.extend(effect(doc, element)?);
    }
    Ok(Some(effects))
}

/// The map that stretches and skews about the anchor's point of `rect`.
fn about(reshape: Reshape, rect: Rect) -> Transform {
    let (x, y) = (
        rect.x + rect.width * reshape.anchor.0,
        rect.y + rect.height * reshape.anchor.1,
    );
    let (sx, sy) = reshape.scale;
    let (kx, ky) = (
        reshape.skew.0.to_radians().tan(),
        reshape.skew.1.to_radians().tan(),
    );
    Transform {
        xx: sx,
        xy: kx,
        x0: x - sx * x - kx * y,
        yx: ky,
        yy: sy,
        y0: y - ky * x - sy * y,
    }
}

/// The fade of a reflection: along `direction`, from the near edge of the
/// reflected box to its far one.
fn fade_line(
    rect: Rect,
    map: &Transform,
    moved: (f64, f64),
    direction: f64,
) -> ((f64, f64), (f64, f64)) {
    let (sin, cos) = direction.to_radians().sin_cos();
    let corners = [
        (rect.x, rect.y),
        (rect.x + rect.width, rect.y),
        (rect.x, rect.y + rect.height),
        (rect.x + rect.width, rect.y + rect.height),
    ]
    .map(|p| {
        let p = map.apply(p);
        (p.0 + moved.0, p.1 + moved.1)
    });
    let count = corners.len() as f64;
    let centre = corners
        .iter()
        .fold((0.0, 0.0), |a, p| (a.0 + p.0 / count, a.1 + p.1 / count));
    let along = |p: (f64, f64)| (p.0 - centre.0) * cos + (p.1 - centre.1) * sin;
    let (low, high) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), &p| {
        (a.min(along(p)), b.max(along(p)))
    });
    let at = |t: f64| (centre.0 + cos * t, centre.1 + sin * t);
    (at(low), at(high))
}

/// The effects laid on a shape whose box is `rect`.
pub fn shape_effects(
    specs: &[EffectSpec],
    rect: Rect,
    palette: &Palette<'_>,
) -> Result<Vec<Effect>, DrawingError> {
    specs
        .iter()
        .map(|spec| {
            let rgba = |c: &Colour| Ok::<_, DrawingError>(c.resolve(palette)?.to_rgba());
            Ok(match spec {
                EffectSpec::Blur { radius } => Effect::Blur { radius: *radius },
                EffectSpec::SoftEdge { radius } => Effect::SoftEdge { radius: *radius },
                EffectSpec::Glow { radius, colour } => Effect::Glow {
                    radius: *radius,
                    colour: rgba(colour)?,
                },
                EffectSpec::InnerShadow {
                    blur,
                    distance,
                    direction,
                    colour,
                } => Effect::InnerShadow {
                    blur: *blur,
                    distance: *distance,
                    direction: *direction,
                    colour: rgba(colour)?,
                },
                EffectSpec::OuterShadow {
                    blur,
                    distance,
                    direction,
                    colour,
                    reshape,
                } => Effect::OuterShadow {
                    blur: *blur,
                    distance: *distance,
                    direction: *direction,
                    colour: rgba(colour)?,
                    transform: about(*reshape, rect),
                },
                EffectSpec::Reflection {
                    blur,
                    distance,
                    direction,
                    reshape,
                    fade_direction,
                    start_alpha,
                    start,
                    end_alpha,
                    end,
                } => {
                    let transform = about(*reshape, rect);
                    let (sin, cos) = direction.to_radians().sin_cos();
                    let moved = (distance * cos, distance * sin);
                    let (from, to) = fade_line(rect, &transform, moved, *fade_direction);
                    Effect::Reflection {
                        blur: *blur,
                        distance: *distance,
                        direction: *direction,
                        transform,
                        fade: Fade {
                            from,
                            to,
                            start_alpha: *start_alpha,
                            start: *start,
                            end_alpha: *end_alpha,
                            end: *end,
                        },
                    }
                }
            })
        })
        .collect()
}

/// A shape's steps with its effects.
pub fn with_effects(steps: Vec<Step>, effects: Vec<Effect>) -> Vec<Step> {
    if effects.is_empty() {
        return steps;
    }
    vec![Step::Group {
        steps,
        opacity: 1.0,
        blend: BlendMode::Normal,
        clip: None,
        effects,
    }]
}
