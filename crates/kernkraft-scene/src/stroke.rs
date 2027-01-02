// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Lines: width, ends, joins, the preset dashes, compound lines and line end
//! shapes (ECMA-376 Part 1, 20.1.10.31 to 20.1.10.35 and 20.1.10.49).

use skia_safe::{
    path_utils, Matrix, Paint as SkiaPaint, PaintCap, PaintJoin, PaintStyle, Path as SkiaPath,
    PathBuilder, PathEffect,
};

use crate::geometry::{Point, Rect};
use crate::path::{FillRule, Path, Polyline};
use crate::prepare::{filled, skia};

/// How far, in layer units, the straight pieces of a curve may stray from it
/// when a line has to be cut into pieces: a tenth of a pixel at five pixels
/// to the point. Neither this nor [`PRECISION`] follows the scale painted at,
/// so a line covers the same area at every scale and its box holds at all of
/// them.
const FLATNESS: f64 = 0.02;

/// The scale the rasteriser's stroker is told it draws at.
const PRECISION: f32 = 16.0;

/// Where the notch of a stealth end is, as a share of its length behind the
/// point.
const NOTCH: f64 = 0.6;

/// The sharpest corner an offset line follows, as the cosine of the angle
/// between its two sides plus one: beyond it the corner would run far away.
const SHARPEST: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cap {
    #[default]
    Flat,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Join {
    #[default]
    Round,
    Bevel,
    /// Sharp corners, bevelled where they would reach more than `limit` line
    /// widths.
    Miter {
        limit: f64,
    },
}

/// The dashes of a line. Each preset is the specification's pattern, where a
/// `1` is a piece of line one width long and a `0` a gap of the same length.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Dash {
    #[default]
    Solid,
    Dot,
    Dash,
    LargeDash,
    DashDot,
    LargeDashDot,
    LargeDashDotDot,
    SystemDash,
    SystemDot,
    SystemDashDot,
    SystemDashDotDot,
    /// Pairs of line and gap, in line widths.
    Custom(Vec<(f64, f64)>),
}

impl Dash {
    /// The lengths of line and gap in turn for a line `width` wide, or none
    /// for a solid line.
    pub fn lengths(&self, width: f64) -> Vec<f64> {
        let pattern = match self {
            Dash::Solid => return Vec::new(),
            Dash::Custom(pairs) => {
                return pairs
                    .iter()
                    .flat_map(|&(line, gap)| [line * width, gap * width])
                    .collect()
            }
            Dash::Dot => "1000",
            Dash::Dash => "1111000",
            Dash::LargeDash => "11111111000",
            Dash::DashDot => "11110001000",
            Dash::LargeDashDot => "111111110001000",
            Dash::LargeDashDotDot => "1111111100010001000",
            Dash::SystemDash => "1110",
            Dash::SystemDot => "10",
            Dash::SystemDashDot => "111010",
            Dash::SystemDashDotDot => "11101010",
        };
        let mut runs: Vec<f64> = Vec::new();
        let mut last = None;
        for bit in pattern.chars() {
            match runs.last_mut() {
                Some(run) if last == Some(bit) => *run += width,
                _ => runs.push(width),
            }
            last = Some(bit);
        }
        runs
    }
}

/// Lines side by side within the width. The side named first is on the left
/// of the path's direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compound {
    #[default]
    Single,
    Double,
    ThickThin,
    ThinThick,
    Triple,
}

impl Compound {
    /// Each line as how far its middle is to the right of the path and how
    /// wide it is, in line widths. The specification draws these and gives no
    /// numbers: a gap is as wide as a thin line, a thick line three thin ones.
    pub(crate) fn rails(self) -> &'static [(f64, f64)] {
        match self {
            Compound::Single => &[(0.0, 1.0)],
            Compound::Double => &[(-1.0 / 3.0, 1.0 / 3.0), (1.0 / 3.0, 1.0 / 3.0)],
            Compound::ThickThin => &[(-0.2, 0.6), (0.4, 0.2)],
            Compound::ThinThick => &[(-0.4, 0.2), (0.2, 0.6)],
            Compound::Triple => &[
                (-5.0 / 12.0, 1.0 / 6.0),
                (0.0, 1.0 / 3.0),
                (5.0 / 12.0, 1.0 / 6.0),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndKind {
    Triangle,
    Stealth,
    Diamond,
    Oval,
    /// Two strokes, open behind.
    Arrow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EndSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl EndSize {
    /// In line widths. The specification names the sizes and gives no
    /// numbers; these are the steps PowerPoint is commonly measured at.
    pub(crate) fn widths(self) -> f64 {
        match self {
            EndSize::Small => 2.0,
            EndSize::Medium => 3.0,
            EndSize::Large => 5.0,
        }
    }
}

/// The shape at one end of an open line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineEnd {
    pub kind: EndKind,
    pub width: EndSize,
    pub length: EndSize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stroke {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    pub dash: Dash,
    pub compound: Compound,
    /// At the path's first point.
    pub head: Option<LineEnd>,
    /// At its last.
    pub tail: Option<LineEnd>,
}

/// The areas a line covers, each to be filled; the line is their union.
pub(crate) fn outlines(path: &Path, stroke: &Stroke) -> Vec<SkiaPath> {
    let width = stroke.width;
    if width <= 0.0 {
        return Vec::new();
    }
    let mut areas = Vec::new();
    // A line is cut into pieces only where it must be moved aside or drawn
    // back; otherwise its curves go to the stroker as they are.
    let pointed = |end: Option<LineEnd>| {
        end.is_some_and(|e| matches!(e.kind, EndKind::Triangle | EndKind::Stealth))
    };
    let cut = stroke.compound != Compound::Single || pointed(stroke.head) || pointed(stroke.tail);
    let lines = path.flatten(FLATNESS);
    if !cut {
        for line in lines.iter().filter(|l| !l.closed) {
            with_ends(line, stroke, &mut areas);
        }
        areas.extend(skia(path, FillRule::NonZero).and_then(|p| widened(&p, width, stroke)));
    } else {
        for line in lines {
            let mut points = line.points.clone();
            if !line.closed {
                points = with_ends(&line, stroke, &mut areas);
            }
            for &(offset, share) in stroke.compound.rails() {
                let rail = offset_by(&points, line.closed, offset * width);
                let mut through = Path::new();
                for (index, &p) in rail.iter().enumerate() {
                    if index == 0 {
                        through.move_to(p);
                    } else {
                        through.line_to(p);
                    }
                }
                if line.closed {
                    through.close();
                }
                let through = skia(&through, FillRule::NonZero);
                areas.extend(through.and_then(|p| widened(&p, share * width, stroke)));
            }
        }
    }
    areas
}

/// The outline of `path` drawn `width` wide with the line's dashes, caps and
/// joins.
fn widened(path: &SkiaPath, width: f64, stroke: &Stroke) -> Option<SkiaPath> {
    let mut style = SkiaPaint::default();
    style.set_style(PaintStyle::Stroke);
    style.set_stroke_width(width as f32);
    style.set_stroke_cap(match stroke.cap {
        Cap::Flat => PaintCap::Butt,
        Cap::Round => PaintCap::Round,
        Cap::Square => PaintCap::Square,
    });
    style.set_stroke_join(match stroke.join {
        Join::Round => PaintJoin::Round,
        Join::Bevel => PaintJoin::Bevel,
        Join::Miter { .. } => PaintJoin::Miter,
    });
    if let Join::Miter { limit } = stroke.join {
        style.set_stroke_miter(limit as f32);
    }
    // Dash lengths go by the whole line's width, for every line of a compound.
    let lengths: Vec<f32> = stroke
        .dash
        .lengths(stroke.width)
        .iter()
        .map(|&l| l as f32)
        .collect();
    // A dash list Skia refuses (none, or all zero) leaves the line solid.
    if let Some(dash) = PathEffect::dash(&lengths, 0.0) {
        style.set_path_effect(dash);
    }
    let mut outline = PathBuilder::new();
    let precise = Matrix::scale((PRECISION, PRECISION));
    path_utils::fill_path_with_paint(path, &style, &mut outline, None, precise)
        .then(|| outline.detach())
        .and_then(filled)
}

/// Adds the shapes of an open line's ends to `areas` and returns the points
/// the line itself runs through, drawn back inside a pointed end.
fn with_ends(line: &Polyline, stroke: &Stroke, areas: &mut Vec<SkiaPath>) -> Vec<Point> {
    let mut points = line.points.clone();
    for (end, at_start) in [(stroke.head, true), (stroke.tail, false)] {
        let Some(end) = end else {
            continue;
        };
        let count = line.points.len();
        let (tip, before) = if at_start {
            (line.points[0], line.points[1])
        } else {
            (line.points[count - 1], line.points[count - 2])
        };
        let long = (tip.0 - before.0).hypot(tip.1 - before.1);
        let ahead = ((tip.0 - before.0) / long, (tip.1 - before.1) / long);
        let length = end.length.widths() * stroke.width;
        let half = end.width.widths() * stroke.width / 2.0;
        // A point `back` behind the tip and `aside` to the right.
        let at = |back: f64, aside: f64| {
            (
                tip.0 - ahead.0 * back - ahead.1 * aside,
                tip.1 - ahead.1 * back + ahead.0 * aside,
            )
        };
        let shape = match end.kind {
            EndKind::Triangle => Path::polygon(&[tip, at(length, half), at(length, -half)]),
            EndKind::Stealth => Path::polygon(&[
                tip,
                at(length, half),
                at(length * NOTCH, 0.0),
                at(length, -half),
            ]),
            EndKind::Diamond => Path::polygon(&[
                at(-length / 2.0, 0.0),
                at(0.0, half),
                at(length / 2.0, 0.0),
                at(0.0, -half),
            ]),
            EndKind::Oval => {
                let round = Path::ellipse(Rect {
                    x: -length / 2.0,
                    y: -half,
                    width: length,
                    height: 2.0 * half,
                });
                round.mapped(|(x, y)| at(x, y))
            }
            EndKind::Arrow => {
                let mut wings = Path::new();
                wings.move_to(at(length, half));
                wings.line_to(tip);
                wings.line_to(at(length, -half));
                let solid = Stroke {
                    cap: Cap::Flat,
                    join: Join::Round,
                    dash: Dash::Solid,
                    ..stroke.clone()
                };
                let wings = skia(&wings, FillRule::NonZero);
                areas.extend(wings.and_then(|p| widened(&p, stroke.width, &solid)));
                continue;
            }
        };
        areas.extend(skia(&shape, FillRule::NonZero));
        if matches!(end.kind, EndKind::Triangle | EndKind::Stealth) {
            if at_start {
                trim_start(&mut points, length / 2.0);
            } else {
                points.reverse();
                trim_start(&mut points, length / 2.0);
                points.reverse();
            }
        }
    }
    points
}

/// Takes `by` of the line's length off its start.
fn trim_start(points: &mut Vec<Point>, mut by: f64) {
    // The points that fall away leave together: one at a time would move all
    // the others for each.
    let mut gone = 0;
    while points.len() - gone > 1 {
        let (a, b) = (points[gone], points[gone + 1]);
        let long = (b.0 - a.0).hypot(b.1 - a.1);
        if long > by {
            let t = by / long;
            points[gone] = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            break;
        }
        by -= long;
        gone += 1;
    }
    points.drain(..gone);
}

/// The line `by` to the right of `points`.
fn offset_by(points: &[Point], closed: bool, by: f64) -> Vec<Point> {
    let count = points.len();
    if by == 0.0 || count < 2 {
        return points.to_vec();
    }
    // The unit normal to the right of the piece from `a` to `b`.
    let normal = |a: Point, b: Point| {
        let long = (b.0 - a.0).hypot(b.1 - a.1);
        (-(b.1 - a.1) / long, (b.0 - a.0) / long)
    };
    (0..count)
        .map(|i| {
            let before =
                (closed || i > 0).then(|| normal(points[(i + count - 1) % count], points[i]));
            let after =
                (closed || i + 1 < count).then(|| normal(points[i], points[(i + 1) % count]));
            let shift = match (before, after) {
                (Some(a), Some(b)) => {
                    let over = 1.0 + a.0 * b.0 + a.1 * b.1;
                    if over < SHARPEST {
                        a
                    } else {
                        ((a.0 + b.0) / over, (a.1 + b.1) / over)
                    }
                }
                (one, other) => one.or(other).unwrap_or((0.0, 0.0)),
            };
            (points[i].0 + shift.0 * by, points[i].1 + shift.1 * by)
        })
        .collect()
}
