// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Paints over an area already clipped to: gradients as shadings (ISO
//! 32000-1, 8.7.4), their see-through stops as soft masks (11.6.5.2), and
//! patterns and tiles as pictures laid side by side.

use std::sync::Arc;

use crate::brush::between;
use crate::geometry::{self, Point, Rect, Transform};
use crate::paint::{Paint, Rgba, Space, Stops};
use crate::path::{FillRule, Path};
use crate::scene::{Bitmap, Step};
use crate::SceneError;

use super::content::{decimal, Content};
use super::draw::Writer;
use super::reference;

/// The straight pieces a mix in linear light is written as, between each two
/// stops.
const LINEAR_PIECES: u32 = 16;
/// The most copies of a tile written one by one; past it the fill is made a
/// picture.
const MOST_TILES: f64 = 40_000.0;
/// How far the outline of a path gradient is straightened from its curves.
const FLATNESS: f64 = 0.05;
/// How far a piece of a gradient reaches under its neighbour, so that no
/// seam shows between them.
const OVERLAP: f64 = 0.25;

/// What a shading runs along.
enum Run {
    Axis(Point, Point),
    Circles(Point, f64, Point, f64),
}

/// The stops with a colour at 0 and at 1, and the mixes in linear light cut
/// into pieces straight in sRGB.
fn samples(stops: &Stops) -> Vec<(f64, [f64; 4])> {
    let straight = |at: f64| {
        let [r, g, b, a] = between(stops, at).map(f64::from);
        if a > 0.0 {
            [r / a, g / a, b / a, a]
        } else {
            [r, g, b, a]
        }
    };
    let own = |c: Rgba| [c.r, c.g, c.b, c.a].map(|v| f64::from(v) / 255.0);
    let mut list: Vec<(f64, [f64; 4])> = Vec::new();
    for (place, &(at, colour)) in stops.list.iter().enumerate() {
        if stops.space == Space::Linear {
            if let Some(&(before, _)) = place.checked_sub(1).and_then(|p| stops.list.get(p)) {
                for piece in 1..LINEAR_PIECES {
                    let t = before + (at - before) * f64::from(piece) / f64::from(LINEAR_PIECES);
                    list.push((t, straight(t)));
                }
            }
        }
        list.push((at, own(colour)));
    }
    list.retain(|&(at, _)| (0.0..=1.0).contains(&at));
    for end in [0.0, 1.0] {
        if list.iter().all(|&(at, _)| at != end) {
            let at = if end == 0.0 { 0 } else { list.len() };
            list.insert(at, (end, straight(end)));
        }
    }
    list
}

/// A stitching function (7.10.4) of the parts of `samples` that `take` picks.
fn function(samples: &[(f64, [f64; 4])], take: fn(&[f64; 4]) -> &[f64]) -> String {
    let written = |c: &[f64; 4]| {
        take(c)
            .iter()
            .map(|&v| decimal(v))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let pieces: String = samples
        .windows(2)
        .map(|pair| {
            format!(
                "<< /FunctionType 2 /Domain [0 1] /C0 [{}] /C1 [{}] /N 1 >> ",
                written(&pair[0].1),
                written(&pair[1].1)
            )
        })
        .collect();
    let inner = samples.len().saturating_sub(2);
    let bounds: String = samples
        .iter()
        .skip(1)
        .take(inner)
        .map(|&(at, _)| format!("{at:.6} "))
        .collect();
    let encode = "0 1 ".repeat(samples.len() - 1);
    format!(
        "<< /FunctionType 3 /Domain [0 1] /Functions [{pieces}] /Bounds [{bounds}] \
         /Encode [{encode}] >>"
    )
}

impl Writer<'_> {
    /// Paints the clip, whose box is `bounds`, with `paint`.
    pub fn paint_over(
        &mut self,
        out: &mut Content,
        paint: &Paint,
        bounds: Rect,
        place: &Transform,
    ) -> Result<(), SceneError> {
        match paint {
            Paint::Solid(colour) => self.flat(out, *colour, bounds),
            Paint::Linear { from, to, stops } => {
                self.shade(out, &Run::Axis(*from, *to), stops, bounds)
            }
            Paint::Radial {
                inner,
                outer,
                stops,
            } => self.rings(out, inner, outer, stops, bounds),
            Paint::Rect {
                inner,
                outer,
                stops,
            } => {
                self.last(out, stops, bounds)?;
                let corners = |r: &Rect| {
                    [
                        (r.x, r.y),
                        (r.x + r.width, r.y),
                        (r.x + r.width, r.y + r.height),
                        (r.x, r.y + r.height),
                    ]
                };
                let (from, to) = (corners(inner), corners(outer));
                for side in 0..4 {
                    let next = (side + 1) % 4;
                    let quad = [from[side], from[next], to[next], to[side]];
                    // Across the side, from the inner box to the outer one.
                    let across = if side % 2 == 0 {
                        (from[side], (from[side].0, to[side].1))
                    } else {
                        (from[side], (to[side].0, from[side].1))
                    };
                    self.piece(out, &quad, across, stops, bounds)?;
                }
                if let Some(&(_, first)) = stops.list.first() {
                    out.save()?;
                    out.clip(&Path::rect(*inner), FillRule::NonZero)?;
                    self.flat(out, first, *inner)?;
                    out.restore()?;
                }
                Ok(())
            }
            Paint::PathGradient {
                outline,
                centre,
                stops,
            } => {
                self.last(out, stops, bounds)?;
                for line in outline.flatten(FLATNESS) {
                    for (i, &a) in line.points.iter().enumerate() {
                        let b = line.points[(i + 1) % line.points.len()];
                        let edge = (b.0 - a.0, b.1 - a.1);
                        let length = edge.0 * edge.0 + edge.1 * edge.1;
                        if length == 0.0 {
                            continue;
                        }
                        // The share of the way to an edge is the distance
                        // towards it over the edge's own distance.
                        let along =
                            ((centre.0 - a.0) * edge.0 + (centre.1 - a.1) * edge.1) / length;
                        let foot = (a.0 + edge.0 * along, a.1 + edge.1 * along);
                        self.piece(out, &[*centre, a, b], (*centre, foot), stops, bounds)?;
                    }
                }
                Ok(())
            }
            Paint::Pattern {
                rows,
                cell,
                foreground,
                background,
            } => {
                if !cell.is_finite() || *cell <= 0.0 {
                    return Ok(());
                }
                let rgba = rows
                    .iter()
                    .flat_map(|row| {
                        (0..8).flat_map(move |column| {
                            let set = row & (0x80 >> column) != 0;
                            let c = if set { foreground } else { background };
                            [c.r, c.g, c.b, c.a]
                        })
                    })
                    .collect();
                let image = Bitmap {
                    width: 8,
                    height: 8,
                    rgba,
                };
                let sized = geometry::scaling(*cell);
                self.tiles(out, &image, &sized, (false, false), false, bounds, place)
            }
            Paint::Tile {
                image,
                placement,
                mirror_x,
                mirror_y,
            } => {
                let held = u64::from(image.width) * u64::from(image.height) * 4;
                if image.rgba.len() as u64 != held {
                    return Err(SceneError::BadGeometry);
                }
                let mirror = (*mirror_x, *mirror_y);
                self.tiles(out, image, placement, mirror, true, bounds, place)
            }
        }
    }

    fn flat(&mut self, out: &mut Content, colour: Rgba, over: Rect) -> Result<(), SceneError> {
        out.save()?;
        self.colour(out, colour, false)?;
        out.op(&[over.x, over.y, over.width, over.height], "re")?;
        out.op(&[], "f")?;
        out.restore()
    }

    /// The colour past a gradient's end.
    fn last(&mut self, out: &mut Content, stops: &Stops, over: Rect) -> Result<(), SceneError> {
        match stops.list.last() {
            Some(&(_, colour)) => self.flat(out, colour, over),
            None => Ok(()),
        }
    }

    /// The part of a gradient inside a polygon.
    fn piece(
        &mut self,
        out: &mut Content,
        corners: &[Point],
        axis: (Point, Point),
        stops: &Stops,
        bounds: Rect,
    ) -> Result<(), SceneError> {
        let count = corners.len() as f64;
        let middle = corners.iter().fold((0.0, 0.0), |sum, p| {
            (sum.0 + p.0 / count, sum.1 + p.1 / count)
        });
        let grown: Vec<Point> = corners
            .iter()
            .map(|p| {
                let from = (p.0 - middle.0, p.1 - middle.1);
                let far = from.0.hypot(from.1);
                let by = if far > 0.0 { OVERLAP / far } else { 0.0 };
                (p.0 + from.0 * by, p.1 + from.1 * by)
            })
            .collect();
        out.save()?;
        out.clip(&Path::polygon(&grown), FillRule::NonZero)?;
        // A side of no depth has nothing to run across.
        if axis.0 != axis.1 {
            self.shade(out, &Run::Axis(axis.0, axis.1), stops, bounds)?;
        }
        out.restore()
    }

    fn rings(
        &mut self,
        out: &mut Content,
        inner: &Rect,
        outer: &Rect,
        stops: &Stops,
        bounds: Rect,
    ) -> Result<(), SceneError> {
        let half = (outer.width / 2.0, outer.height / 2.0);
        if half.0 <= 0.0 || half.1 <= 0.0 {
            return self.last(out, stops, bounds);
        }
        let middle = (outer.x + half.0, outer.y + half.1);
        let start = (
            (inner.x + inner.width / 2.0 - middle.0) / half.0,
            (inner.y + inner.height / 2.0 - middle.1) / half.1,
        );
        let radius = (inner.width / outer.width + inner.height / outer.height) / 2.0;
        if start.0.hypot(start.1) + radius >= 1.0 {
            return self.last(out, stops, bounds);
        }
        // Where the outer ellipse is the unit circle.
        let unit = Transform {
            xx: half.0,
            yy: half.1,
            x0: middle.0,
            y0: middle.1,
            ..Transform::default()
        };
        let back = geometry::inverse(&unit).ok_or(SceneError::BadGeometry)?;
        out.save()?;
        out.transform(&unit)?;
        let run = Run::Circles(start, radius, (0.0, 0.0), 1.0);
        self.shade(out, &run, stops, geometry::mapped(bounds, &back))?;
        out.restore()
    }

    fn shade(
        &mut self,
        out: &mut Content,
        run: &Run,
        stops: &Stops,
        bounds: Rect,
    ) -> Result<(), SceneError> {
        if stops.list.is_empty() {
            return Ok(());
        }
        let samples = samples(stops);
        let (kind, coords) = match *run {
            Run::Axis(a, b) => (2, vec![a.0, a.1, b.0, b.1]),
            Run::Circles(a, r, b, s) => (3, vec![a.0, a.1, r, b.0, b.1, s]),
        };
        let coords: Vec<String> = coords.into_iter().map(decimal).collect();
        let shading = |space: &str, function: String| {
            format!(
                "<< /ShadingType {kind} /ColorSpace /{space} /Coords [{}] /Function {function} \
                 /Extend [true true] >>",
                coords.join(" ")
            )
        };
        let colours = self.object(&shading("DeviceRGB", function(&samples, |c| &c[..3])))?;
        let colours = self.shading(colours);
        out.save()?;
        if samples.iter().any(|(_, c)| c[3] < 1.0) {
            let alpha = self.object(&shading("DeviceGray", function(&samples, |c| &c[3..])))?;
            let alpha = self.shading(alpha);
            let mut mask = Content::new();
            mask.named(&alpha, "sh")?;
            let form = self.form_object(bounds, "DeviceGray", mask)?;
            let state = self.state(format!(
                "/SMask << /S /Luminosity /G {} >>",
                reference(form)
            ));
            out.named(&state, "gs")?;
        }
        out.named(&colours, "sh")?;
        out.restore()
    }

    /// A picture repeated over `bounds`, `placement` taking its pixels to
    /// where the first copy stands.
    #[allow(clippy::too_many_arguments)]
    fn tiles(
        &mut self,
        out: &mut Content,
        image: &Bitmap,
        placement: &Transform,
        mirror: (bool, bool),
        smooth: bool,
        bounds: Rect,
        place: &Transform,
    ) -> Result<(), SceneError> {
        let (width, height) = (f64::from(image.width), f64::from(image.height));
        let Some(back) = geometry::inverse(placement) else {
            return Ok(());
        };
        if width == 0.0 || height == 0.0 {
            return Ok(());
        }
        let over = geometry::mapped(bounds, &back);
        let columns = (
            (over.x / width).floor(),
            ((over.x + over.width) / width).ceil(),
        );
        let rows = (
            (over.y / height).floor(),
            ((over.y + over.height) / height).ceil(),
        );
        if (columns.1 - columns.0) * (rows.1 - rows.0) > MOST_TILES {
            let tile = Paint::Tile {
                image: Arc::new(image.clone()),
                placement: *placement,
                mirror_x: mirror.0,
                mirror_y: mirror.1,
            };
            let step = Step::Fill {
                path: Path::rect(bounds),
                paint: tile,
                rule: FillRule::NonZero,
            };
            return self.whole(out, &step, place);
        }
        let id = self.image_object(&image.rgba, image.width, image.height, smooth)?;
        let name = self.xobject(id);
        // One side of one copy: where it starts and which way it runs.
        let side = |index: f64, size: f64, mirrored: bool| {
            if mirrored && index.rem_euclid(2.0) == 1.0 {
                ((index + 1.0) * size, -size)
            } else {
                (index * size, size)
            }
        };
        out.save()?;
        out.transform(placement)?;
        for row in 0..(rows.1 - rows.0) as u32 {
            for column in 0..(columns.1 - columns.0) as u32 {
                let (x, across) = side(columns.0 + f64::from(column), width, mirror.0);
                let (y, down) = side(rows.0 + f64::from(row), height, mirror.1);
                out.save()?;
                out.op(&[across, 0.0, 0.0, -down, x, y + down], "cm")?;
                out.named(&name, "Do")?;
                out.restore()?;
            }
        }
        out.restore()
    }
}
