// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The coverage of a fill: how much of each device pixel the inside of a
//! path covers, by area. ISO 32000-1:2008, 8.5.3.3 (the nonzero winding
//! number and even-odd rules) and 10.6.2 (the flatness tolerance).
//!
//! The path is moved to device pixels and its curves are cut into lines
//! no further than the flatness tolerance from the curve. Each line adds,
//! to every pixel of every row it crosses, the signed share of the pixel
//! that lies to the right of it within the row, and the rest of its height
//! to the pixel after; a running sum along the row is then the winding
//! number of each pixel weighted by area. The nonzero rule takes its
//! magnitude, at most 1; the even-odd rule folds it into the distance to
//! the nearest even number. The coverage of a pixel is so the exact area
//! of the inside within it, however thin the shape, wherever the winding
//! number within the pixel takes only 0 and one value of magnitude 1;
//! where edges of several contours meet inside one pixel, the area-weighted
//! winding number stands for it.
//!
//! A curve whose control points all lie outside the area being covered is
//! replaced by its chord: to the right of the area, above it or below it,
//! neither covers a pixel of it; to the left, both add the same height to
//! each row, because what a path adds to a row depends only on where it
//! enters and leaves the row's height.

use tiny_skia::{IntSize, Mask, Path, PathSegment, Point, Transform};

use super::canvas::Area;
use crate::content::FillRule;

/// The flatness tolerance this device uses, in device pixels: the default
/// a flatness of 0 asks for (Table 57), and the coarsest it draws with
/// (10.6.2).
pub(super) const DEVICE_FLATNESS: f32 = 0.125;

/// The flatness tolerance to cut curves with, in device pixels, for the
/// state's flatness `flatness` (10.6.2): 0 gives the device's default
/// (Table 57), and no value is coarser than it.
pub(super) fn tolerance(flatness: f64) -> f32 {
    if flatness.is_finite() && flatness > 0.0 {
        (flatness as f32).clamp(f32::MIN_POSITIVE, DEVICE_FLATNESS)
    } else {
        DEVICE_FLATNESS
    }
}

/// The coverage of a fill over part of a target: `mask` is `area`'s size,
/// and its top-left value is pixel (`area.x`, `area.y`) of the target.
pub(super) struct Coverage {
    pub area: Area,
    pub mask: Mask,
}

impl Coverage {
    /// The coverage as a mask of the whole target, `width` by `height`.
    pub fn into_mask(self, width: u32, height: u32) -> Option<Mask> {
        if (self.area.x, self.area.y, self.area.width, self.area.height) == (0, 0, width, height) {
            return Some(self.mask);
        }
        let mut out = Mask::new(width, height)?;
        let row = self.area.width as usize;
        for (index, line) in self.mask.data().chunks_exact(row).enumerate() {
            let to = (self.area.y as usize + index) * width as usize + self.area.x as usize;
            out.data_mut()[to..to + row].copy_from_slice(line);
        }
        Some(out)
    }
}

/// The coverage of the inside of `path`, moved to the target's pixels by
/// `transform`, over a target `width` by `height`, by `rule`, with curves
/// cut to `tolerance` pixels. `None` when the path covers no pixel of the
/// target or a number is not finite.
pub(super) fn fill(
    path: &Path,
    transform: Transform,
    rule: FillRule,
    width: u32,
    height: u32,
    tolerance: f32,
) -> Option<Coverage> {
    let target = Area {
        x: 0,
        y: 0,
        width,
        height,
    };
    let area = Area::of_bounds(path.bounds(), transform, 0.0)?.intersect(target)?;
    let mut cells = Cells::new(area)?;
    flatten(path, transform, area, tolerance, &mut |from, to| {
        cells.line(from, to);
    });
    Some(Coverage {
        area,
        mask: cells.into_mask(rule)?,
    })
}

/// The point `p` moved by `ts`.
fn map(ts: &Transform, p: Point) -> Point {
    Point::from_xy(
        ts.sx * p.x + ts.kx * p.y + ts.tx,
        ts.ky * p.x + ts.sy * p.y + ts.ty,
    )
}

/// Gives `emit` the lines of `path` in the target's pixels, every subpath
/// closed (8.5.3.3.1: a fill closes each open subpath).
fn flatten(
    path: &Path,
    ts: Transform,
    area: Area,
    tolerance: f32,
    emit: &mut dyn FnMut(Point, Point),
) {
    let mut start: Option<Point> = None;
    let mut last = Point::zero();
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                if let Some(start) = start {
                    emit(last, start);
                }
                last = map(&ts, p);
                start = Some(last);
            }
            PathSegment::LineTo(p) => {
                let p = map(&ts, p);
                emit(last, p);
                last = p;
            }
            PathSegment::QuadTo(c, p) => {
                let points = [last, map(&ts, c), map(&ts, p)];
                curve(&points, area, tolerance, emit);
                last = points[2];
            }
            PathSegment::CubicTo(c1, c2, p) => {
                let points = [last, map(&ts, c1), map(&ts, c2), map(&ts, p)];
                curve(&points, area, tolerance, emit);
                last = points[3];
            }
            PathSegment::Close => {
                if let Some(start) = start {
                    emit(last, start);
                    last = start;
                }
            }
        }
    }
    if let Some(start) = start {
        emit(last, start);
    }
}

/// Whether the control points `points` all lie outside `area`, on one
/// side of it.
fn outside(points: &[Point], area: Area) -> bool {
    let (left, top) = (area.x as f32, area.y as f32);
    let (right, bottom) = (area.right() as f32, area.bottom() as f32);
    points.iter().all(|p| p.x >= right)
        || points.iter().all(|p| p.x <= left)
        || points.iter().all(|p| p.y <= top)
        || points.iter().all(|p| p.y >= bottom)
}

/// Gives `emit` the lines of the quadratic (three points) or cubic (four)
/// Bezier curve `points`, each no further than `tolerance` from the curve.
///
/// The number of lines is Wang's bound for a curve of degree `n` cut at
/// equal steps of its parameter: `sqrt(n (n - 1) / 8 * M / tolerance)`,
/// `M` the largest second difference of the control points. It is at
/// most `u16::MAX`.
fn curve(points: &[Point], area: Area, tolerance: f32, emit: &mut dyn FnMut(Point, Point)) {
    let first = points[0];
    let end = points[points.len() - 1];
    if outside(points, area) {
        emit(first, end);
        return;
    }
    let degree = (points.len() - 1) as f32;
    let largest = points
        .windows(3)
        .map(|w| {
            let x = w[0].x - 2.0 * w[1].x + w[2].x;
            let y = w[0].y - 2.0 * w[1].y + w[2].y;
            (x * x + y * y).sqrt()
        })
        .fold(0.0_f32, f32::max);
    let count = (degree * (degree - 1.0) / 8.0 * largest / tolerance)
        .sqrt()
        .ceil()
        .clamp(1.0, f32::from(u16::MAX)) as u32;
    let mut from = first;
    for step in 1..=count {
        let to = if step == count {
            end
        } else {
            at(points, step as f32 / count as f32)
        };
        emit(from, to);
        from = to;
    }
}

/// The point of the Bezier curve `points` at parameter `t`.
fn at(points: &[Point], t: f32) -> Point {
    let s = 1.0 - t;
    let blend = |f: fn(&Point) -> f32| match points {
        [a, b, c] => s * s * f(a) + 2.0 * s * t * f(b) + t * t * f(c),
        [a, b, c, d] => {
            s * s * s * f(a) + 3.0 * s * s * t * f(b) + 3.0 * s * t * t * f(c) + t * t * t * f(d)
        }
        _ => f(&points[0]),
    };
    Point::from_xy(blend(|p| p.x), blend(|p| p.y))
}

/// The signed area each line adds to the pixels of an area, row by row,
/// with one cell past the right edge of each row for the height a line in
/// the last column hands on.
struct Cells {
    area: Area,
    width: usize,
    height: usize,
    stride: usize,
    cells: Vec<f32>,
}

impl Cells {
    fn new(area: Area) -> Option<Self> {
        let (width, height) = (area.width as usize, area.height as usize);
        let stride = width.checked_add(1)?;
        Some(Cells {
            area,
            width,
            height,
            stride,
            cells: vec![0.0; stride.checked_mul(height)?],
        })
    }

    /// Adds the line from `from` to `to`, in the target's pixels.
    fn line(&mut self, from: Point, to: Point) {
        let (x0, y0) = (from.x - self.area.x as f32, from.y - self.area.y as f32);
        let (x1, y1) = (to.x - self.area.x as f32, to.y - self.area.y as f32);
        if ![x0, y0, x1, y1].iter().all(|n| n.is_finite()) || y0 == y1 {
            return;
        }
        // The direction is the sign of the winding number the line adds.
        let (direction, (xa, ya), (xb, yb)) = if y0 < y1 {
            (1.0, (x0, y0), (x1, y1))
        } else {
            (-1.0, (x1, y1), (x0, y0))
        };
        let height = self.height as f32;
        if yb <= 0.0 || ya >= height {
            return;
        }
        let x_at = |y: f32| xa + (y - ya) * (xb - xa) / (yb - ya);
        let (top, bottom) = (ya.max(0.0), yb.min(height));
        let (x_top, x_bottom) = (x_at(top), x_at(bottom));

        // The parts left of the area and right of it are moved onto its
        // edges: left, they add their height to every pixel of the row;
        // right, nothing.
        let width = self.width as f32;
        let mut cuts = [top, bottom, bottom, bottom];
        let mut count = 1;
        for edge in [0.0, width] {
            if (x_top - edge) * (x_bottom - edge) < 0.0 {
                let y = top + (edge - x_top) * (bottom - top) / (x_bottom - x_top);
                cuts[count] = y.clamp(top, bottom);
                count += 1;
            }
        }
        cuts[count] = bottom;
        cuts[1..count].sort_by(f32::total_cmp);
        for piece in cuts[..=count].windows(2) {
            let (y_from, y_to) = (piece[0], piece[1]);
            if y_to > y_from {
                let clamp = |x: f32| x.clamp(0.0, width);
                self.piece(
                    (clamp(x_at(y_from)), y_from),
                    (clamp(x_at(y_to)), y_to),
                    direction,
                );
            }
        }
    }

    /// Adds a line inside the area, from `(x0, y0)` down to `(x1, y1)`,
    /// row by row.
    fn piece(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32), direction: f32) {
        let slope = (x1 - x0) / (y1 - y0);
        let first = y0.floor() as usize;
        let last = (y1.ceil() as usize).min(self.height);
        for row in first..last {
            let top = y0.max(row as f32);
            let bottom = y1.min((row + 1) as f32);
            if bottom <= top {
                continue;
            }
            let from = x0 + (top - y0) * slope;
            let to = x0 + (bottom - y0) * slope;
            self.span(row, from, to, (bottom - top) * direction);
        }
    }

    /// Adds a line within one row, from `x0` to `x1`, `height` its signed
    /// height in the row, column by column.
    fn span(&mut self, row: usize, x0: f32, x1: f32, height: f32) {
        let (left, right) = (x0.min(x1), x0.max(x1));
        if right == left {
            self.cell(row, left, left, height);
            return;
        }
        let mut from = left;
        while from < right {
            let to = (from.floor() + 1.0).min(right);
            self.cell(row, from, to, height * (to - from) / (right - left));
            from = to;
        }
    }

    /// Adds a line lying within one column, from `x0` to `x1` across it,
    /// of signed height `height`: the column gets the share of the height
    /// right of the line, the next the rest.
    fn cell(&mut self, row: usize, x0: f32, x1: f32, height: f32) {
        let column = x0.min(x1).floor();
        if column < 0.0 || column as usize >= self.width {
            return;
        }
        let right_of = 1.0 - ((x0 + x1) / 2.0 - column);
        let at = row * self.stride + column as usize;
        self.cells[at] += height * right_of;
        self.cells[at + 1] += height * (1.0 - right_of);
    }

    /// The coverage of each pixel by `rule`, 0 to 255.
    fn into_mask(self, rule: FillRule) -> Option<Mask> {
        let mut data = Vec::with_capacity(self.width * self.height);
        for row in self.cells.chunks_exact(self.stride) {
            let mut winding = 0.0_f32;
            for cell in &row[..self.width] {
                winding += cell;
                let coverage = match rule {
                    FillRule::NonZeroWinding => winding.abs().min(1.0),
                    FillRule::EvenOdd => {
                        let folded = winding.abs() % 2.0;
                        if folded > 1.0 {
                            2.0 - folded
                        } else {
                            folded
                        }
                    }
                };
                data.push((coverage * f32::from(u8::MAX)).round() as u8);
            }
        }
        Mask::from_vec(data, IntSize::from_wh(self.area.width, self.area.height)?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use tiny_skia::{PathBuilder, Rect};

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Path {
        PathBuilder::from_rect(Rect::from_xywh(x, y, width, height).unwrap())
    }

    fn total(coverage: &Coverage) -> f32 {
        coverage
            .mask
            .data()
            .iter()
            .map(|&v| f32::from(v) / 255.0)
            .sum()
    }

    fn value(coverage: &Coverage, x: i32, y: i32) -> u8 {
        let a = coverage.area;
        if x < a.x || y < a.y || x >= a.right() || y >= a.bottom() {
            return 0;
        }
        coverage.mask.data()[((y - a.y) as u32 * a.width + (x - a.x) as u32) as usize]
    }

    fn cover(path: &Path, rule: FillRule) -> Coverage {
        fill(path, Transform::identity(), rule, 32, 32, DEVICE_FLATNESS).unwrap()
    }

    #[test]
    fn a_rectangle_a_fifth_of_a_pixel_wide_always_gets_ink() {
        // 20 offsets across one pixel, both ways round.
        for step in 0..20 {
            let offset = step as f32 / 20.0;
            for path in [
                rect(4.0 + offset, 2.0, 0.2, 10.0),
                rect(2.0, 4.0 + offset, 10.0, 0.2),
            ] {
                let coverage = cover(&path, FillRule::NonZeroWinding);
                let ink = total(&coverage);
                assert!(ink > 0.0, "no ink at offset {offset}");
                // Its area is 2 pixels; each of the 10 pixels it crosses
                // (20 when it straddles a column) rounds by at most half a
                // step of 255.
                assert!((ink - 2.0).abs() <= 20.0 * 0.5 / 255.0, "{ink} at {offset}");
            }
        }
    }

    #[test]
    fn a_unit_square_on_whole_pixels_covers_one_pixel() {
        let coverage = cover(&rect(3.0, 5.0, 1.0, 1.0), FillRule::NonZeroWinding);
        for y in 0..32 {
            for x in 0..32 {
                let want = if (x, y) == (3, 5) { 255 } else { 0 };
                assert_eq!(value(&coverage, x, y), want, "pixel ({x}, {y})");
            }
        }
    }

    #[test]
    fn a_unit_square_half_a_pixel_off_covers_four_quarters() {
        let coverage = cover(&rect(3.5, 5.5, 1.0, 1.0), FillRule::NonZeroWinding);
        // A quarter of 255, rounded.
        let quarter = 64;
        for y in 0..32 {
            for x in 0..32 {
                let want = if (3..=4).contains(&x) && (5..=6).contains(&y) {
                    quarter
                } else {
                    0
                };
                assert_eq!(value(&coverage, x, y), want, "pixel ({x}, {y})");
            }
        }
        let coverage = cover(&rect(3.5, 5.0, 1.0, 1.0), FillRule::NonZeroWinding);
        assert_eq!(value(&coverage, 3, 5), 128);
        assert_eq!(value(&coverage, 4, 5), 128);
    }

    /// The five-pointed star drawn in one stroke, its centre pentagon
    /// wound twice: inside for nonzero, a hole for even-odd.
    fn star() -> Path {
        let mut builder = PathBuilder::new();
        let (cx, cy, r) = (16.0_f32, 16.0_f32, 14.0_f32);
        for k in 0..5 {
            let angle = -std::f32::consts::FRAC_PI_2 + k as f32 * 4.0 * std::f32::consts::PI / 5.0;
            let (x, y) = (cx + r * angle.cos(), cy + r * angle.sin());
            if k == 0 {
                builder.move_to(x, y);
            } else {
                builder.line_to(x, y);
            }
        }
        builder.close();
        builder.finish().unwrap()
    }

    #[test]
    fn the_centre_of_a_star_is_inside_for_nonzero_and_a_hole_for_even_odd() {
        let nonzero = cover(&star(), FillRule::NonZeroWinding);
        let even_odd = cover(&star(), FillRule::EvenOdd);
        assert_eq!(value(&nonzero, 16, 16), 255);
        assert_eq!(value(&even_odd, 16, 16), 0);
        // A point of the star is wound once: inside for both.
        assert_eq!(value(&nonzero, 16, 5), 255);
        assert_eq!(value(&even_odd, 16, 5), 255);
        // The corners are outside for both.
        assert_eq!(value(&nonzero, 1, 31), 0);
        assert_eq!(value(&even_odd, 1, 31), 0);
    }

    #[test]
    fn an_open_subpath_is_closed() {
        let mut builder = PathBuilder::new();
        builder.move_to(2.0, 2.0);
        builder.line_to(6.0, 2.0);
        builder.line_to(6.0, 6.0);
        builder.line_to(2.0, 6.0);
        let coverage = cover(&builder.finish().unwrap(), FillRule::NonZeroWinding);
        assert!((total(&coverage) - 16.0).abs() < 1e-3);
    }

    #[test]
    fn a_shape_past_the_left_edge_still_covers_what_is_inside() {
        // Half of it left of the target: the half inside is 8 by 4.
        let coverage = cover(&rect(-8.0, 2.0, 16.0, 4.0), FillRule::NonZeroWinding);
        assert!((total(&coverage) - 32.0).abs() < 1e-3);
        assert_eq!(value(&coverage, 0, 3), 255);
    }

    #[test]
    fn a_circle_covers_its_area() {
        let path = PathBuilder::from_circle(16.0, 16.0, 10.0).unwrap();
        let coverage = cover(&path, FillRule::NonZeroWinding);
        let area = std::f32::consts::PI * 100.0;
        // The lines lie inside the curve by at most the tolerance, along
        // the whole circumference.
        let slack = 2.0 * std::f32::consts::PI * 10.0 * DEVICE_FLATNESS;
        assert!(
            (total(&coverage) - area).abs() <= slack,
            "{}",
            total(&coverage)
        );
    }

    #[test]
    fn a_shape_outside_the_target_covers_nothing() {
        assert!(fill(
            &rect(40.0, 40.0, 4.0, 4.0),
            Transform::identity(),
            FillRule::NonZeroWinding,
            32,
            32,
            DEVICE_FLATNESS
        )
        .is_none());
    }

    #[test]
    fn the_tolerance_is_the_flatness_at_most_the_devices() {
        assert_eq!(tolerance(0.0), DEVICE_FLATNESS);
        assert_eq!(tolerance(1.0), DEVICE_FLATNESS);
        assert_eq!(tolerance(100.0), DEVICE_FLATNESS);
        assert_eq!(tolerance(0.05), 0.05);
        assert_eq!(tolerance(f64::NAN), DEVICE_FLATNESS);
        assert_eq!(tolerance(-1.0), DEVICE_FLATNESS);
    }
}
