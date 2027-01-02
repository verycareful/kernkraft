// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Areas combined with one another, and taken apart into the pieces that do
//! not touch.

use skia_safe::{op, Path as SkiaPath, PathOp as SkiaOp, PathVerb};

use crate::geometry::{Point, Rect};
use crate::path::{FillRule, Path, Segment};
use crate::prepare::skia;
use crate::SceneError;

/// Points taken along each curve where a contour is measured: enough that
/// what a curve reaches is missed by far less than a slide's unit of length.
const STEPS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathOp {
    Union,
    Intersect,
    /// The first area less the second.
    Subtract,
    /// What one covers and not the other.
    Xor,
}

/// The two areas, each filled by the even and odd rule, combined. The result
/// has no contour that crosses another, and is empty where nothing is left.
pub fn combine(one: &Path, two: &Path, how: PathOp) -> Result<Path, SceneError> {
    let area = |p: &Path| skia(p, FillRule::EvenOdd).unwrap_or_default();
    let how = match how {
        PathOp::Union => SkiaOp::Union,
        PathOp::Intersect => SkiaOp::Intersect,
        PathOp::Subtract => SkiaOp::Difference,
        PathOp::Xor => SkiaOp::XOR,
    };
    op(&area(one), &area(two), how)
        .map(|path| from_skia(&path))
        .ok_or(SceneError::BadGeometry)
}

fn from_skia(path: &SkiaPath) -> Path {
    let mut segments = Vec::new();
    for record in path.iter() {
        let p: Vec<Point> = record
            .points()
            .iter()
            .map(|p| (f64::from(p.x), f64::from(p.y)))
            .collect();
        // Each record starts with the point the one before ended at.
        segments.push(match (record.verb(), p.as_slice()) {
            (PathVerb::Move, [a, ..]) => Segment::MoveTo(*a),
            (PathVerb::Line, [_, a]) => Segment::LineTo(*a),
            (PathVerb::Quad | PathVerb::Conic, [_, c, a]) => Segment::QuadTo(*c, *a),
            (PathVerb::Cubic, [_, c, d, a]) => Segment::CubicTo(*c, *d, *a),
            (PathVerb::Close, _) => Segment::Close,
            _ => continue,
        });
    }
    Path { segments }
}

/// Points along one contour, curves taken in steps.
fn outline(contour: &[Segment]) -> Vec<Point> {
    let mut points: Vec<Point> = Vec::new();
    let mix = |a: Point, b: Point, t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    for segment in contour {
        let from = points.last().copied().unwrap_or_default();
        match *segment {
            Segment::MoveTo(p) | Segment::LineTo(p) => points.push(p),
            Segment::QuadTo(c, p) => points.extend((1..=STEPS).map(|i| {
                let t = i as f64 / STEPS as f64;
                mix(mix(from, c, t), mix(c, p, t), t)
            })),
            Segment::CubicTo(c, d, p) => points.extend((1..=STEPS).map(|i| {
                let t = i as f64 / STEPS as f64;
                let (a, b, e) = (mix(from, c, t), mix(c, d, t), mix(d, p, t));
                mix(mix(a, b, t), mix(b, e, t), t)
            })),
            Segment::Close => {}
        }
    }
    points
}

fn holds(polygon: &[Point], (x, y): Point) -> bool {
    let mut inside = false;
    for (i, a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
            inside = !inside;
        }
    }
    inside
}

fn contours(path: &Path) -> Vec<&[Segment]> {
    let starts: Vec<usize> = path
        .segments
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s, Segment::MoveTo(_)))
        .map(|(i, _)| i)
        .collect();
    let ends = starts.iter().skip(1).copied().chain([path.segments.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&from, to)| &path.segments[from..to])
        .collect()
}

/// The pieces of an area with no crossing contours: each outer contour with
/// the holes directly inside it.
pub fn pieces(path: &Path) -> Vec<Path> {
    let parts = contours(path);
    let flat: Vec<Vec<Point>> = parts.iter().map(|c| outline(c)).collect();
    // A contour is inside another where most of its points are: they may
    // share some.
    let inside = |a: usize, b: usize| {
        let held = flat[a].iter().filter(|&&p| holds(&flat[b], p)).count();
        a != b && held * 2 > flat[a].len()
    };
    let around: Vec<Vec<usize>> = (0..parts.len())
        .map(|i| (0..parts.len()).filter(|&j| inside(i, j)).collect())
        .collect();
    (0..parts.len())
        .filter(|&i| around[i].len().is_multiple_of(2))
        .map(|outer| {
            let mut segments = parts[outer].to_vec();
            for hole in 0..parts.len() {
                if around[hole].len() == around[outer].len() + 1 && around[hole].contains(&outer) {
                    segments.extend_from_slice(parts[hole]);
                }
            }
            Path { segments }
        })
        .collect()
}

/// The box of the area itself, not of its curves' control points. `None` for a
/// path with no point.
pub fn extent(path: &Path) -> Option<Rect> {
    let mut ends = None;
    for (x, y) in contours(path).into_iter().flat_map(outline) {
        let (l, t, r, b): (f64, f64, f64, f64) = ends.unwrap_or((x, y, x, y));
        ends = Some((l.min(x), t.min(y), r.max(x), b.max(y)));
    }
    ends.map(|(l, t, r, b)| Rect {
        x: l,
        y: t,
        width: r - l,
        height: b - t,
    })
}
