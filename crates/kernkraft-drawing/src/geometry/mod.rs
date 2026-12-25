// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Shape geometry: preset and custom shapes worked out at a size, as paths
//! the drawing steps take (ECMA-376 Part 1, 20.1.9).

use std::borrow::Cow;
use std::f64::consts::{FRAC_PI_2, TAU};

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{FillRule, Paint, Path, Rect, Rgba, Step};

mod custom;
mod definition;
mod drag;
mod formula;
mod preset;
mod preset_data;
mod warp_data;

pub use drag::drag_handle;
pub use formula::GuideFault;
pub use preset::preset_names;

use definition::{AxisSpec, Command, Definition, Guide, Spot};
use formula::Guides;

use crate::fill::{fill_step, Fill};
use crate::frame::Surroundings;
use crate::line::{line_step, Line};
use crate::xml::{self, ANGLE_UNITS, EMU_PER_POINT};
use crate::DrawingError;

/// How a path takes the shape's fill (`ST_PathFillMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathFill {
    None,
    Normal,
    Lighten,
    LightenLess,
    Darken,
    DarkenLess,
}

impl PathFill {
    /// The colour a path of this kind takes of the shape's fill colour. The
    /// specification names the kinds and gives no amounts: these are the
    /// colours PowerPoint writes into its PDF export, worked on the sRGB
    /// values.
    fn colour(self, colour: Rgba) -> Rgba {
        let (towards, share) = match self {
            PathFill::None | PathFill::Normal => return colour,
            PathFill::Lighten => (255.0, 0.4),
            PathFill::LightenLess => (255.0, 0.2),
            PathFill::Darken => (0.0, 0.4),
            PathFill::DarkenLess => (0.0, 0.2),
        };
        // Between the channel and 0 or 255, so the rounded value is a byte.
        let mix = |c: u8| (f64::from(c) + (towards - f64::from(c)) * share).round() as u8;
        Rgba {
            r: mix(colour.r),
            g: mix(colour.g),
            b: mix(colour.b),
            a: colour.a,
        }
    }

    /// `paint` as a path of this kind takes it. A picture keeps its colours.
    fn paint(self, mut paint: Paint) -> Paint {
        match &mut paint {
            Paint::Solid(colour) => *colour = self.colour(*colour),
            Paint::Linear { stops, .. }
            | Paint::Radial { stops, .. }
            | Paint::Rect { stops, .. }
            | Paint::PathGradient { stops, .. } => {
                for (_, colour) in &mut stops.list {
                    *colour = self.colour(*colour);
                }
            }
            Paint::Pattern {
                foreground,
                background,
                ..
            } => {
                *foreground = self.colour(*foreground);
                *background = self.colour(*background);
            }
            Paint::Tile { .. } => {}
        }
        paint
    }
}

/// The steps that draw a shape: each of its paths filled and then outlined,
/// in the standard's order. Points are from the box's top left corner, so
/// `around`'s frame starts there too.
pub fn shape_steps(
    outline: &Outline,
    fill: &Fill,
    line: Option<&Line>,
    around: &Surroundings<'_>,
) -> Result<Vec<Step>, DrawingError> {
    let mut steps = Vec::new();
    for one in &outline.paths {
        if one.fill != PathFill::None {
            // PowerPoint's export fills a shape's paths by the even-odd rule.
            let step = fill_step(fill, one.path.clone(), FillRule::EvenOdd, around)?;
            steps.extend(step.map(|step| match step {
                Step::Fill { path, paint, rule } => Step::Fill {
                    path,
                    paint: one.fill.paint(paint),
                    rule,
                },
                other => other,
            }));
        }
        if let (true, Some(line)) = (one.stroke, line) {
            steps.extend(line_step(line, one.path.clone(), around)?);
        }
    }
    Ok(steps)
}

/// What a shape is shaped as.
#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    /// A preset shape by its `ST_ShapeType` name.
    Preset(String),
    Custom(Box<CustomGeometry>),
}

/// The geometry of a `custGeom` element.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomGeometry(Definition);

/// The values a shape sets its geometry's adjustments to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Adjustments(Vec<Guide>);

impl Adjustments {
    /// The adjustments of the `avLst` inside `node`.
    pub(crate) fn inside(doc: &XmlDoc, node: NodeId) -> Result<Adjustments, DrawingError> {
        Ok(Adjustments(custom::adjustments(doc, node)?.into_owned()))
    }

    /// Each adjustment as a name and its number.
    pub fn values(values: &[(&str, i64)]) -> Adjustments {
        Adjustments(
            values
                .iter()
                .map(|&(name, value)| Guide {
                    name: Cow::Owned(name.to_owned()),
                    formula: Cow::Owned(format!("val {value}")),
                })
                .collect(),
        )
    }
}

impl Geometry {
    /// The `prstGeom` or `custGeom` of a shape's properties, with its
    /// adjustments.
    pub fn read(
        doc: &XmlDoc,
        properties: NodeId,
    ) -> Result<Option<(Geometry, Adjustments)>, DrawingError> {
        if let Some(node) = xml::child(doc, properties, "prstGeom") {
            let name = xml::required(doc, node, "prst")?.to_owned();
            let set = custom::adjustments(doc, node)?.into_owned();
            return Ok(Some((Geometry::Preset(name), Adjustments(set))));
        }
        let Some(node) = xml::child(doc, properties, "custGeom") else {
            return Ok(None);
        };
        let geometry = CustomGeometry(custom::definition(doc, node)?);
        Ok(Some((
            Geometry::Custom(Box::new(geometry)),
            Adjustments::default(),
        )))
    }
}

/// A shape's size in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// One path of a shape, in points from its box's top left corner.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlinePath {
    pub path: Path,
    pub fill: PathFill,
    pub stroke: bool,
}

/// Where a connector can attach, and the angle it leaves at, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Connection {
    pub at: (f64, f64),
    pub angle: f64,
}

/// One adjustment a handle changes, between its ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub adjustment: String,
    pub min: f64,
    pub max: f64,
}

/// A handle that is dragged to change the shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Handle {
    pub at: (f64, f64),
    /// Whether `first` and `second` follow a radius and an angle, not x
    /// and y.
    pub polar: bool,
    pub first: Option<Axis>,
    pub second: Option<Axis>,
}

/// A shape worked out at one size.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub paths: Vec<OutlinePath>,
    pub text_box: Rect,
    pub connections: Vec<Connection>,
    pub handles: Vec<Handle>,
}

fn guide(guides: &mut Guides, one: &Guide) -> Result<(), DrawingError> {
    guides
        .define(&one.name, &one.formula)
        .map_err(|why| DrawingError::Guide {
            name: one.name.to_string(),
            why,
        })
}

fn value(guides: &Guides, token: &str) -> Result<f64, DrawingError> {
    guides.value(token).map_err(|why| DrawingError::Guide {
        name: token.to_owned(),
        why,
    })
}

fn point(guides: &Guides, at: &Spot) -> Result<(f64, f64), DrawingError> {
    Ok((value(guides, &at.x)?, value(guides, &at.y)?))
}

/// The shape of `geometry` at `size`, with `adjust` in place of the
/// adjustments it starts from.
pub fn outline(
    geometry: &Geometry,
    size: Size,
    adjust: &Adjustments,
) -> Result<Outline, DrawingError> {
    let definition = match geometry {
        Geometry::Preset(name) => {
            preset::definition(name).ok_or_else(|| DrawingError::UnknownShape(name.clone()))?
        }
        Geometry::Custom(custom) => &custom.0,
    };
    let preset = matches!(geometry, Geometry::Preset(_));
    worked(definition, preset, size, adjust)
}

/// Each adjustment of a geometry by name, with the value the shape sets it to
/// or the geometry's own. A value that is not a plain number is left out.
pub fn adjustment_values(
    geometry: &Geometry,
    adjust: &Adjustments,
) -> Result<Vec<(String, i64)>, DrawingError> {
    let definition = match geometry {
        Geometry::Preset(name) => {
            preset::definition(name).ok_or_else(|| DrawingError::UnknownShape(name.clone()))?
        }
        Geometry::Custom(custom) => &custom.0,
    };
    Ok(definition
        .adjustments
        .iter()
        .filter_map(|one| {
            let set = adjust.0.iter().find(|a| a.name == one.name).unwrap_or(one);
            let value = set.formula.strip_prefix("val ")?.trim().parse().ok()?;
            Some((one.name.to_string(), value))
        })
        .collect())
}

/// The paths of a preset text warp (20.1.9.19) in a box of this size.
pub(crate) fn warp_outline(
    name: &str,
    size: Size,
    adjust: &Adjustments,
) -> Result<Outline, DrawingError> {
    let at = warp_data::WARPS
        .binary_search_by_key(&name, |(n, _)| n)
        .map_err(|_| DrawingError::UnknownShape(name.to_owned()))?;
    worked(&warp_data::WARPS[at].1, true, size, adjust)
}

/// The names of every preset text warp.
pub fn warp_names() -> impl Iterator<Item = &'static str> {
    warp_data::WARPS.iter().map(|(name, _)| *name)
}

fn worked(
    definition: &Definition,
    preset: bool,
    size: Size,
    adjust: &Adjustments,
) -> Result<Outline, DrawingError> {
    // A shape with no width or height still has guides that divide by it; one
    // EMU stands for nothing.
    let emu = |points: f64| (points.abs() * EMU_PER_POINT).max(1.0);
    if !size.width.is_finite() || !size.height.is_finite() {
        return Err(DrawingError::BadSize);
    }
    let mut guides = Guides::new(emu(size.width), emu(size.height), preset);
    for one in definition.adjustments.iter() {
        let set = adjust.0.iter().find(|a| a.name == one.name);
        guide(&mut guides, set.unwrap_or(one))?;
    }
    for one in definition.guides.iter() {
        guide(&mut guides, one)?;
    }
    let pt = |(x, y): (f64, f64)| (x / EMU_PER_POINT, y / EMU_PER_POINT);
    let spot = |at: &Spot| point(&guides, at).map(pt);
    let paths = definition
        .paths
        .iter()
        .map(|spec| {
            let scale = |own: f64, shape: &str| -> Result<f64, DrawingError> {
                Ok(if own > 0.0 {
                    value(&guides, shape)? / own
                } else {
                    1.0
                })
            };
            let (sx, sy) = (scale(spec.width, "w")?, scale(spec.height, "h")?);
            Ok(OutlinePath {
                path: drawn(&guides, &spec.commands, |(x, y)| pt((x * sx, y * sy)))?,
                fill: spec.fill,
                stroke: spec.stroke,
            })
        })
        .collect::<Result<Vec<_>, DrawingError>>()?;
    let text_box = match &definition.text_box {
        Some([l, t, r, b]) => {
            let (left, top) = pt((value(&guides, l)?, value(&guides, t)?));
            let (right, bottom) = pt((value(&guides, r)?, value(&guides, b)?));
            Rect {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            }
        }
        None => Rect {
            x: 0.0,
            y: 0.0,
            width: size.width.abs(),
            height: size.height.abs(),
        },
    };
    let connections = definition
        .connections
        .iter()
        .map(|site| {
            Ok(Connection {
                at: spot(&site.at)?,
                angle: value(&guides, &site.angle)? / ANGLE_UNITS,
            })
        })
        .collect::<Result<_, DrawingError>>()?;
    let axis = |spec: &Option<AxisSpec>| -> Result<Option<Axis>, DrawingError> {
        spec.as_ref()
            .map(|a| {
                Ok(Axis {
                    adjustment: a.guide.to_string(),
                    min: value(&guides, &a.min)?,
                    max: value(&guides, &a.max)?,
                })
            })
            .transpose()
    };
    let handles = definition
        .handles
        .iter()
        .map(|h| {
            Ok(Handle {
                at: spot(&h.at)?,
                polar: h.polar,
                first: axis(&h.first)?,
                second: axis(&h.second)?,
            })
        })
        .collect::<Result<_, DrawingError>>()?;
    Ok(Outline {
        paths,
        text_box,
        connections,
        handles,
    })
}

/// The path of `commands`, worked in the path's space and placed by `to`,
/// which must keep straight lines straight.
fn drawn(
    guides: &Guides,
    commands: &[Command],
    to: impl Fn((f64, f64)) -> (f64, f64),
) -> Result<Path, DrawingError> {
    let mut path = Path::new();
    let mut at = (0.0, 0.0);
    let mut start = at;
    for command in commands {
        match command {
            Command::Move(a) => {
                at = point(guides, a)?;
                start = at;
                path.move_to(to(at));
            }
            Command::Line(a) => {
                at = point(guides, a)?;
                path.line_to(to(at));
            }
            Command::Quad(a, b) => {
                let control = point(guides, a)?;
                at = point(guides, b)?;
                path.quad_to(to(control), to(at));
            }
            Command::Cubic(a, b, c) => {
                let (first, second) = (point(guides, a)?, point(guides, b)?);
                at = point(guides, c)?;
                path.cubic_to(to(first), to(second), to(at));
            }
            Command::Arc(wr, hr, from, sweep) => {
                let radii = (value(guides, wr)?, value(guides, hr)?);
                let from = value(guides, from)? / ANGLE_UNITS;
                let sweep = value(guides, sweep)? / ANGLE_UNITS;
                at = arc(
                    &mut path,
                    at,
                    radii,
                    from.to_radians(),
                    sweep.to_radians(),
                    &to,
                );
            }
            Command::Close => {
                path.close();
                at = start;
            }
        }
    }
    Ok(path)
}

/// Adds the arc of an ellipse that leaves `at`, and returns where it ends
/// (20.1.9.3). Its angles are those seen from the centre, not the ellipse's
/// parameter.
fn arc(
    path: &mut Path,
    at: (f64, f64),
    (wr, hr): (f64, f64),
    from: f64,
    sweep: f64,
    to: &impl Fn((f64, f64)) -> (f64, f64),
) -> (f64, f64) {
    // The parameter of the point seen at `angle`, on the same turn of the
    // circle.
    let parameter = |angle: f64| {
        let near = (wr * angle.sin()).atan2(hr * angle.cos());
        near + TAU * ((angle - near) / TAU).round()
    };
    let sweep = sweep.clamp(-TAU, TAU);
    let (start, end) = (parameter(from), parameter(from + sweep));
    let centre = (at.0 - wr * start.cos(), at.1 - hr * start.sin());
    let on = |t: f64| (centre.0 + wr * t.cos(), centre.1 + hr * t.sin());
    let along = |t: f64| (-wr * t.sin(), hr * t.cos());
    // A cubic is within 0.03% of the radius for a quarter turn or less.
    let pieces = ((end - start).abs() / FRAC_PI_2).ceil().max(1.0);
    let step = (end - start) / pieces;
    let handle = 4.0 / 3.0 * (step / 4.0).tan();
    // A whole turn or less takes four pieces or fewer.
    for piece in 0..pieces as u32 {
        let t0 = start + step * f64::from(piece);
        let t1 = t0 + step;
        let (p0, p1) = (on(t0), on(t1));
        let (d0, d1) = (along(t0), along(t1));
        path.cubic_to(
            to((p0.0 + handle * d0.0, p0.1 + handle * d0.1)),
            to((p1.0 - handle * d1.0, p1.1 - handle * d1.1)),
            to(p1),
        );
    }
    on(end)
}
