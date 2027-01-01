// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Fitting a substitute face to the font it stands in for: ISO 32000-1:2008,
//! 9.6.2.2 (a font that is not embedded), 9.8.1 and Table 122 (`ItalicAngle`
//! and `StemV` of the font descriptor) and 9.2.4 (glyph widths in thousandths
//! of an em).
//!
//! The text is placed with the widths the PDF gives, so each glyph of the
//! substitute is scaled horizontally to its width. A face lighter than the
//! bold font it replaces is emboldened until its vertical stems are as wide
//! as the `StemV` the font declares (the standard 14 fonts' `StdVW` when the
//! font has no descriptor), and an upright face standing in for an italic
//! font is slanted by its `ItalicAngle`. Every change is made to the outline
//! itself, so filling, stroking and clipping all use the same shape.

use kernkraft_font::{Outline, Point, Program, Segment};

use crate::content::{DEFAULT_MITER_LIMIT, GLYPH_UNITS_PER_EM};
use crate::font::embed::{glyph_of, stem_width};
use crate::font::Font;
use crate::render::glyphs::{wanted_style, Characters, BOLD};

/// What a substitute face needs to look like the font it stands in for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fit {
    /// The horizontal shear that slants the outline: `-tan(ItalicAngle)`,
    /// since the angle is counterclockwise from the vertical. 0 for none.
    shear: f32,
    /// The stem the font declares and the face's own, in thousandths of an
    /// em, when the font asks for bold and the face is lighter.
    stems: Option<(f64, f64)>,
}

impl Fit {
    /// The fit to `font` of a face of `weight`, italic or not, read as
    /// `program` with its glyphs reached as `characters` gives.
    pub(super) fn new(
        font: &Font,
        weight: u16,
        italic: bool,
        program: &Program<'_>,
        characters: &Characters,
    ) -> Fit {
        let wanted = wanted_style(font);
        let descriptor = font.descriptor();
        let standard = font.standard();
        let angle = descriptor
            .map(|d| d.italic_angle)
            .filter(|angle| *angle != 0.0)
            .or_else(|| standard.map(|s| s.italic_angle))
            .unwrap_or(0.0);
        let shear = if wanted.italic && !italic {
            -angle.to_radians().tan() as f32
        } else {
            0.0
        };
        let declared = descriptor
            .map(|d| d.stem_v)
            .filter(|stem| *stem > 0.0)
            .or_else(|| standard.map(|s| f64::from(s.std_vw)));
        let stems = if wanted.bold && weight < BOLD {
            let own = match characters {
                Characters::Cmap => stem_width(program, |c| glyph_of(program, c)),
                Characters::Names(found) => stem_width(program, |c| found.get(&c).copied()),
            };
            declared.zip(own.map(|stem| stem * thousandths(program)))
        } else {
            None
        };
        Fit { shear, stems }
    }

    /// `outline`, a glyph of `program` in its design units, scaled
    /// horizontally to `width` (thousandths of an em; `None` when the PDF
    /// states none), emboldened and slanted as the fit asks.
    pub(super) fn apply(
        &self,
        outline: &Outline,
        program: &Program<'_>,
        advance: Option<f32>,
        width: Option<f64>,
    ) -> Outline {
        let per_thousandth = thousandths(program);
        let x_scale = match (advance, width) {
            (Some(advance), Some(width)) if advance > 0.0 && width > 0.0 => {
                width / (f64::from(advance) * per_thousandth)
            }
            _ => 1.0,
        };
        let mut fitted = map_points(outline, |p| Point::new(p.x * x_scale as f32, p.y));
        if let Some((declared, own)) = self.stems {
            let missing = declared - own * x_scale;
            if missing > 0.0 {
                fitted = embolden(&fitted, (missing / per_thousandth) as f32);
            }
        }
        if self.shear != 0.0 {
            fitted = map_points(&fitted, |p| Point::new(p.x + p.y * self.shear, p.y));
        }
        fitted
    }
}

/// Thousandths of an em per design unit of `program`.
fn thousandths(program: &Program<'_>) -> f64 {
    f64::from(program.font_matrix()[0]) * GLYPH_UNITS_PER_EM
}

fn map_points(outline: &Outline, f: impl Fn(Point) -> Point) -> Outline {
    let segments = outline
        .segments
        .iter()
        .map(|segment| match *segment {
            Segment::MoveTo(p) => Segment::MoveTo(f(p)),
            Segment::LineTo(p) => Segment::LineTo(f(p)),
            Segment::QuadTo(c, p) => Segment::QuadTo(f(c), f(p)),
            Segment::CubicTo(a, b, p) => Segment::CubicTo(f(a), f(b), f(p)),
            Segment::Close => Segment::Close,
        })
        .collect();
    Outline { segments }
}

/// A point of an outline: its segment and its place among the segment's
/// points.
type Slot = (usize, usize);

/// `outline` with every stem `amount` wider: each edge moves `amount / 2`
/// away from the ink. A point, on or off the curve, moves to where the
/// edges of the control polygon on either side of it meet once moved; where
/// the edges meet at so sharp an angle that the point would move further
/// than the miter limit allows a stroke's corner to reach (8.4.3.5, the
/// limit the graphics state starts with in Table 52), it moves along the
/// bisector by `amount / 2` alone.
pub(super) fn embolden(outline: &Outline, amount: f32) -> Outline {
    let contours = contours(outline);
    let area: f32 = contours
        .iter()
        .map(|contour| signed_area(outline, contour))
        .sum();
    if area == 0.0 || amount <= 0.0 {
        return outline.clone();
    }
    // The ink is on the left of the direction of travel when the outer
    // contours run counterclockwise, on the right when they run clockwise;
    // a hole runs the other way, so one side holds for every contour.
    let side = area.signum();
    let half = amount / 2.0;
    let mut out = outline.clone();
    for contour in &contours {
        let points = points(outline, contour);
        if points.len() != contour.len() {
            continue;
        }
        for (index, &slot) in contour.iter().enumerate() {
            let (Some(previous), Some(next)) = (
                distinct(&points, index, false),
                distinct(&points, index, true),
            ) else {
                continue;
            };
            let at = points[index];
            if let (Some((dx, dy)), Some(moved)) = (
                offset(previous, at, next, side, half),
                point_mut(&mut out, slot),
            ) {
                *moved = Point::new(at.x + dx, at.y + dy);
            }
        }
    }
    out
}

/// The points of each contour, in order: a contour starts at a `MoveTo` and
/// ends at a `Close` or at the next `MoveTo`.
fn contours(outline: &Outline) -> Vec<Vec<Slot>> {
    let mut all = Vec::new();
    let mut current = Vec::new();
    for (index, segment) in outline.segments.iter().enumerate() {
        let count = match segment {
            Segment::MoveTo(_) => {
                if !current.is_empty() {
                    all.push(std::mem::take(&mut current));
                }
                1
            }
            Segment::LineTo(_) => 1,
            Segment::QuadTo(..) => 2,
            Segment::CubicTo(..) => 3,
            Segment::Close => {
                if !current.is_empty() {
                    all.push(std::mem::take(&mut current));
                }
                0
            }
        };
        current.extend((0..count).map(|slot| (index, slot)));
    }
    if !current.is_empty() {
        all.push(current);
    }
    all
}

/// The points of a contour, as [`contours`] lists them.
fn points(outline: &Outline, contour: &[Slot]) -> Vec<Point> {
    contour
        .iter()
        .filter_map(|&slot| point(outline, slot))
        .collect()
}

fn point(outline: &Outline, (segment, slot): Slot) -> Option<Point> {
    match (outline.segments.get(segment)?, slot) {
        (Segment::MoveTo(p) | Segment::LineTo(p), 0) => Some(*p),
        (Segment::QuadTo(c, _) | Segment::CubicTo(c, _, _), 0) => Some(*c),
        (Segment::QuadTo(_, p) | Segment::CubicTo(_, p, _), 1) => Some(*p),
        (Segment::CubicTo(_, _, p), 2) => Some(*p),
        _ => None,
    }
}

fn point_mut(outline: &mut Outline, (segment, slot): Slot) -> Option<&mut Point> {
    match (outline.segments.get_mut(segment)?, slot) {
        (Segment::MoveTo(p) | Segment::LineTo(p), 0) => Some(p),
        (Segment::QuadTo(c, _) | Segment::CubicTo(c, _, _), 0) => Some(c),
        (Segment::QuadTo(_, p) | Segment::CubicTo(_, p, _), 1) => Some(p),
        (Segment::CubicTo(_, _, p), 2) => Some(p),
        _ => None,
    }
}

/// Twice the signed area of a contour's control polygon (the shoelace
/// formula): positive when it runs counterclockwise with y up.
fn signed_area(outline: &Outline, contour: &[Slot]) -> f32 {
    let points = points(outline, contour);
    (0..points.len())
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            a.x * b.y - b.x * a.y
        })
        .sum()
}

/// The nearest point before (or after, when `forward`) `index` in the
/// closed contour `points` that is not at the same place, if any.
fn distinct(points: &[Point], index: usize, forward: bool) -> Option<Point> {
    let n = points.len();
    let at = points[index];
    (1..n)
        .map(|step| {
            if forward {
                points[(index + step) % n]
            } else {
                points[(index + n - step) % n]
            }
        })
        .find(|p| *p != at)
}

/// How far `at` moves so that both the edge from `previous` and the edge to
/// `next` move `half` away from the ink.
fn offset(previous: Point, at: Point, next: Point, side: f32, half: f32) -> Option<(f32, f32)> {
    let (n1, n2) = (normal(previous, at, side)?, normal(at, next, side)?);
    let sum = (n1.0 + n2.0, n1.1 + n2.1);
    let cosine_sum = 1.0 + n1.0 * n2.0 + n1.1 * n2.1;
    let limit = DEFAULT_MITER_LIMIT as f32;
    // The miter reaches `half * sqrt(2 / cosine_sum)` from the point.
    if cosine_sum * limit * limit >= 2.0 {
        return Some((sum.0 * half / cosine_sum, sum.1 * half / cosine_sum));
    }
    let length = sum.0.hypot(sum.1);
    if length > 0.0 {
        Some((sum.0 * half / length, sum.1 * half / length))
    } else {
        Some((n1.0 * half, n1.1 * half))
    }
}

/// The unit normal of the edge from `a` to `b` that points away from the
/// ink; `None` for an edge of no length.
fn normal(a: Point, b: Point, side: f32) -> Option<(f32, f32)> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx.hypot(dy);
    (length > 0.0).then_some((side * dy / length, -side * dx / length))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn polygon(points: &[(f32, f32)]) -> Vec<Segment> {
        let mut segments = vec![Segment::MoveTo(Point::new(points[0].0, points[0].1))];
        segments.extend(
            points[1..]
                .iter()
                .map(|&(x, y)| Segment::LineTo(Point::new(x, y))),
        );
        segments.push(Segment::Close);
        segments
    }

    fn all_points(outline: &Outline) -> Vec<(f32, f32)> {
        contours(outline)
            .iter()
            .flatten()
            .map(|&slot| {
                let p = point(outline, slot).unwrap();
                (p.x, p.y)
            })
            .collect()
    }

    fn square(x0: f32, y0: f32, x1: f32, y1: f32, counterclockwise: bool) -> Vec<Segment> {
        if counterclockwise {
            polygon(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
        } else {
            polygon(&[(x0, y0), (x0, y1), (x1, y1), (x1, y0)])
        }
    }

    #[test]
    fn a_square_grows_by_half_the_amount_on_each_side_whichever_way_it_runs() {
        for counterclockwise in [true, false] {
            let outline = Outline {
                segments: square(0.0, 0.0, 100.0, 100.0, counterclockwise),
            };
            let bold = embolden(&outline, 20.0);
            let mut points = all_points(&bold);
            points.sort_by(|a, b| a.partial_cmp(b).unwrap());
            assert_eq!(
                points,
                [
                    (-10.0, -10.0),
                    (-10.0, 110.0),
                    (110.0, -10.0),
                    (110.0, 110.0)
                ]
            );
        }
    }

    #[test]
    fn the_counter_of_a_ring_shrinks() {
        // A ring: the outer square counterclockwise, the counter clockwise.
        let mut segments = square(0.0, 0.0, 100.0, 100.0, true);
        segments.extend(square(30.0, 30.0, 70.0, 70.0, false));
        let bold = embolden(&Outline { segments }, 20.0);
        let points = all_points(&bold);
        let mut counter = points[4..].to_vec();
        counter.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(
            counter,
            [(40.0, 40.0), (40.0, 60.0), (60.0, 40.0), (60.0, 60.0)]
        );
    }

    #[test]
    fn a_contour_closed_by_a_line_to_its_start_moves_its_start_once() {
        let outline = Outline {
            segments: polygon(&[
                (0.0, 0.0),
                (100.0, 0.0),
                (100.0, 100.0),
                (0.0, 100.0),
                (0.0, 0.0),
            ]),
        };
        let points = all_points(&embolden(&outline, 20.0));
        assert_eq!(points[0], (-10.0, -10.0));
        assert_eq!(points[4], (-10.0, -10.0));
    }

    #[test]
    fn a_spike_sharper_than_the_miter_limit_moves_by_half_the_amount() {
        // A thin triangle: its tip turns by almost the whole half turn.
        let outline = Outline {
            segments: polygon(&[(0.0, 0.0), (1000.0, 1.0), (0.0, 2.0)]),
        };
        let tip = all_points(&embolden(&outline, 20.0))[1];
        let moved = (tip.0 - 1000.0).hypot(tip.1 - 1.0);
        assert!((moved - 10.0).abs() < 1e-3, "{moved}");
    }

    #[test]
    fn nothing_moves_when_there_is_nothing_to_add() {
        let outline = Outline {
            segments: square(0.0, 0.0, 100.0, 100.0, true),
        };
        assert_eq!(embolden(&outline, 0.0), outline);
    }
}
