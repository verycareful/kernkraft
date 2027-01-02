// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Paths of lines and Bezier curves, and their flattening into polylines.

use crate::geometry::{Point, Rect};

/// Which points a path that crosses itself holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

/// One step of a path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    MoveTo(Point),
    LineTo(Point),
    QuadTo(Point, Point),
    CubicTo(Point, Point, Point),
    Close,
}

/// Contours of lines and curves.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Path {
    pub segments: Vec<Segment>,
}

/// A contour as straight pieces.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Polyline {
    pub points: Vec<Point>,
    pub closed: bool,
}

/// The most times a curve is halved: 2^16 pieces is far finer than a pixel on
/// any picture within the pixel limit, and ends the recursion for any input.
const MOST_HALVINGS: u32 = 16;

/// A curve is flattened no finer than this share of how far it reaches, which
/// bounds its points at some hundreds however large a file makes it.
const FINEST_SHARE: f64 = 1e-5;

/// `tolerance`, or coarser for a curve too large for it to be worth the points.
fn scaled(tolerance: f64, from: Point, to: &[Point]) -> f64 {
    let reach = to.iter().fold(0.0_f64, |most, p| {
        most.max((p.0 - from.0).abs()).max((p.1 - from.1).abs())
    });
    tolerance.max(reach * FINEST_SHARE)
}

/// The distance of a cubic's control points from the ends, as a share of the
/// radius, that draws a quarter circle: 4/3 (sqrt 2 - 1).
const QUARTER_CIRCLE: f64 = 0.552_284_749_830_793_4;

impl Path {
    pub fn new() -> Path {
        Path::default()
    }

    pub fn move_to(&mut self, to: Point) {
        self.segments.push(Segment::MoveTo(to));
    }

    pub fn line_to(&mut self, to: Point) {
        self.segments.push(Segment::LineTo(to));
    }

    pub fn quad_to(&mut self, control: Point, to: Point) {
        self.segments.push(Segment::QuadTo(control, to));
    }

    pub fn cubic_to(&mut self, first: Point, second: Point, to: Point) {
        self.segments.push(Segment::CubicTo(first, second, to));
    }

    pub fn close(&mut self) {
        self.segments.push(Segment::Close);
    }

    /// A closed path through `points`.
    pub fn polygon(points: &[Point]) -> Path {
        let mut path = Path::new();
        for (index, &point) in points.iter().enumerate() {
            if index == 0 {
                path.move_to(point);
            } else {
                path.line_to(point);
            }
        }
        path.close();
        path
    }

    pub fn rect(r: Rect) -> Path {
        let (right, bottom) = (r.x + r.width, r.y + r.height);
        Path::polygon(&[(r.x, r.y), (right, r.y), (right, bottom), (r.x, bottom)])
    }

    /// The ellipse inside `r`.
    pub fn ellipse(r: Rect) -> Path {
        let (rx, ry) = (r.width / 2.0, r.height / 2.0);
        let (cx, cy) = (r.x + rx, r.y + ry);
        let (kx, ky) = (rx * QUARTER_CIRCLE, ry * QUARTER_CIRCLE);
        let mut path = Path::new();
        path.move_to((cx + rx, cy));
        path.cubic_to((cx + rx, cy + ky), (cx + kx, cy + ry), (cx, cy + ry));
        path.cubic_to((cx - kx, cy + ry), (cx - rx, cy + ky), (cx - rx, cy));
        path.cubic_to((cx - rx, cy - ky), (cx - kx, cy - ry), (cx, cy - ry));
        path.cubic_to((cx + kx, cy - ry), (cx + rx, cy - ky), (cx + rx, cy));
        path.close();
        path
    }

    /// The path with every point, control points included, moved by `map`,
    /// which must keep straight lines straight and ratios along them.
    pub(crate) fn mapped(&self, map: impl Fn(Point) -> Point) -> Path {
        let segments = self
            .segments
            .iter()
            .map(|segment| match *segment {
                Segment::MoveTo(a) => Segment::MoveTo(map(a)),
                Segment::LineTo(a) => Segment::LineTo(map(a)),
                Segment::QuadTo(a, b) => Segment::QuadTo(map(a), map(b)),
                Segment::CubicTo(a, b, c) => Segment::CubicTo(map(a), map(b), map(c)),
                Segment::Close => Segment::Close,
            })
            .collect();
        Path { segments }
    }

    pub(crate) fn is_finite(&self) -> bool {
        let finite = |p: &Point| p.0.is_finite() && p.1.is_finite();
        self.segments.iter().all(|segment| match segment {
            Segment::MoveTo(a) | Segment::LineTo(a) => finite(a),
            Segment::QuadTo(a, b) => finite(a) && finite(b),
            Segment::CubicTo(a, b, c) => finite(a) && finite(b) && finite(c),
            Segment::Close => true,
        })
    }

    /// The contours as polylines no further than `tolerance` from the curves.
    /// Points that repeat the one before them are left out.
    pub(crate) fn flatten(&self, tolerance: f64) -> Vec<Polyline> {
        let mut lines = Vec::new();
        let mut points: Vec<Point> = Vec::new();
        let mut start = (0.0, 0.0);
        let finish = |points: &mut Vec<Point>, closed: bool, lines: &mut Vec<Polyline>| {
            let mut taken = std::mem::take(points);
            taken.dedup();
            if closed && taken.len() > 1 && taken.first() == taken.last() {
                taken.pop();
            }
            if taken.len() > 1 {
                lines.push(Polyline {
                    points: taken,
                    closed,
                });
            }
        };
        for segment in &self.segments {
            // A segment after a close goes on from the closed contour's start.
            if points.is_empty() && !matches!(segment, Segment::MoveTo(_)) {
                points.push(start);
            }
            let from = points.last().copied().unwrap_or(start);
            match *segment {
                Segment::MoveTo(to) => {
                    finish(&mut points, false, &mut lines);
                    start = to;
                    points.push(to);
                }
                Segment::LineTo(to) => points.push(to),
                Segment::QuadTo(c, to) => {
                    let tolerance = scaled(tolerance, from, &[c, to]);
                    let third =
                        |a: Point| (a.0 + (c.0 - a.0) * 2.0 / 3.0, a.1 + (c.1 - a.1) * 2.0 / 3.0);
                    cubic(
                        [from, third(from), third(to), to],
                        tolerance,
                        0,
                        &mut points,
                    );
                }
                Segment::CubicTo(a, b, to) => {
                    let tolerance = scaled(tolerance, from, &[a, b, to]);
                    cubic([from, a, b, to], tolerance, 0, &mut points);
                }
                Segment::Close => finish(&mut points, true, &mut lines),
            }
        }
        finish(&mut points, false, &mut lines);
        lines
    }
}

/// Appends the curve's points after its first, halving it until its control
/// points lie within `tolerance` of its chord.
fn cubic(curve: [Point; 4], tolerance: f64, depth: u32, out: &mut Vec<Point>) {
    let [p0, p1, p2, p3] = curve;
    let chord = (p3.0 - p0.0, p3.1 - p0.1);
    let length = chord.0.hypot(chord.1);
    let off = |p: Point| {
        if length > 0.0 {
            ((p.0 - p0.0) * chord.1 - (p.1 - p0.1) * chord.0).abs() / length
        } else {
            (p.0 - p0.0).hypot(p.1 - p0.1)
        }
    };
    if depth >= MOST_HALVINGS || off(p1).max(off(p2)) <= tolerance {
        out.push(p3);
        return;
    }
    let mid = |a: Point, b: Point| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let (a, b, c) = (mid(p0, p1), mid(p1, p2), mid(p2, p3));
    let (d, e) = (mid(a, b), mid(b, c));
    let f = mid(d, e);
    cubic([p0, a, d, f], tolerance, depth + 1, out);
    cubic([f, e, c, p3], tolerance, depth + 1, out);
}
