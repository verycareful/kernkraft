// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The colour of a paint or a picture at a point of layer space, as
//! premultiplied channels from 0 to 1.

use std::cell::OnceCell;

use crate::geometry::{self, Point, Rect, Transform};
use crate::paint::{Paint, Rgba, Space, Stops};
use crate::path::Polyline;
use crate::scene::{Adjust, Bitmap, Crop};

/// The weights of red, green and blue in a grey of the same lightness
/// (ITU-R BT.709).
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// How far, in layer units, the pieces of a shaped gradient's outline may
/// stray from it: a hundredth of a point shows in no gradient.
const OUTLINE_FLATNESS: f64 = 0.01;

pub(crate) fn premultiplied(colour: Rgba) -> [f32; 4] {
    let alpha = f32::from(colour.a) / 255.0;
    let part = |v: u8| f32::from(v) / 255.0 * alpha;
    [part(colour.r), part(colour.g), part(colour.b), alpha]
}

/// sRGB to linear light and back (IEC 61966-2-1).
fn linear(v: f32) -> f32 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn encoded(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// The colour a share `t` of the way along the stops.
fn between(stops: &Stops, t: f64) -> [f32; 4] {
    let list = &stops.list;
    let after = list.partition_point(|&(at, _)| at <= t);
    let (Some(&(from, a)), Some(&(to, b))) = (list.get(after.wrapping_sub(1)), list.get(after))
    else {
        // Before the first stop or past the last, or no stops at all.
        let end = if after == 0 {
            list.first()
        } else {
            list.last()
        };
        return end.map_or([0.0; 4], |&(_, colour)| premultiplied(colour));
    };
    let share = ((t - from) / (to - from)) as f32;
    let channel = |a: u8, b: u8| {
        let (a, b) = (f32::from(a) / 255.0, f32::from(b) / 255.0);
        match stops.space {
            Space::Srgb => a + (b - a) * share,
            Space::Linear => encoded(linear(a) + (linear(b) - linear(a)) * share),
        }
    };
    let alpha = (f32::from(a.a) + (f32::from(b.a) - f32::from(a.a)) * share) / 255.0;
    [
        channel(a.r, b.r) * alpha,
        channel(a.g, b.g) * alpha,
        channel(a.b, b.b) * alpha,
        alpha,
    ]
}

fn centre(r: &Rect) -> Point {
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

/// Where `p` lies between the ellipse in `inner` (0) and the one in `outer`
/// (1). Measured where the outer ellipse is the unit circle; the inner one is
/// taken as a circle there, which it is when the two have the same shape.
fn ring(p: Point, inner: &Rect, outer: &Rect) -> f64 {
    let (middle, half) = (centre(outer), (outer.width / 2.0, outer.height / 2.0));
    if half.0 <= 0.0 || half.1 <= 0.0 {
        return 1.0;
    }
    let unit = |q: Point| ((q.0 - middle.0) / half.0, (q.1 - middle.1) / half.1);
    let (u, c) = (unit(p), unit(centre(inner)));
    let r = (inner.width / outer.width + inner.height / outer.height) / 2.0;
    // |u - c (1 - t)| = r + (1 - r) t, solved for t.
    let d = (u.0 - c.0, u.1 - c.1);
    let a = c.0 * c.0 + c.1 * c.1 - (1.0 - r) * (1.0 - r);
    let b = 2.0 * (d.0 * c.0 + d.1 * c.1 - r * (1.0 - r));
    let k = d.0 * d.0 + d.1 * d.1 - r * r;
    if a >= 0.0 {
        // The inner circle reaches the outer: no rings lie between them.
        return 1.0;
    }
    let root = (b * b - 4.0 * a * k).max(0.0).sqrt();
    ((-b - root) / (2.0 * a)).clamp(0.0, 1.0)
}

/// Where `p` lies between the frame `inner` (0) and `outer` (1).
fn frame(p: Point, inner: &Rect, outer: &Rect) -> f64 {
    let along = |p: f64, low: f64, high: f64, out_low: f64, out_high: f64| {
        if p < low {
            (low - p) / (low - out_low)
        } else if p > high {
            (p - high) / (out_high - high)
        } else {
            0.0
        }
    };
    let x = along(
        p.0,
        inner.x,
        inner.x + inner.width,
        outer.x,
        outer.x + outer.width,
    );
    let y = along(
        p.1,
        inner.y,
        inner.y + inner.height,
        outer.y,
        outer.y + outer.height,
    );
    x.max(y).clamp(0.0, 1.0)
}

/// Where `p` lies on the way from `from` (0) to the outline (1), along the
/// ray through `p`.
fn towards_edge(p: Point, from: Point, outline: &[Polyline]) -> f64 {
    let ray = (p.0 - from.0, p.1 - from.1);
    let mut nearest = f64::INFINITY;
    for line in outline {
        let count = line.points.len();
        for i in 0..count {
            let (a, b) = (line.points[i], line.points[(i + 1) % count]);
            let edge = (b.0 - a.0, b.1 - a.1);
            let cross = ray.0 * edge.1 - ray.1 * edge.0;
            if cross == 0.0 {
                continue;
            }
            let to = (a.0 - from.0, a.1 - from.1);
            let reach = (to.0 * edge.1 - to.1 * edge.0) / cross;
            let along = (to.0 * ray.1 - to.1 * ray.0) / cross;
            if reach > 0.0 && (0.0..=1.0).contains(&along) {
                nearest = nearest.min(reach);
            }
        }
    }
    (1.0 / nearest).clamp(0.0, 1.0)
}

/// A paint made ready to be asked for many points.
pub(crate) enum Sampler<'a> {
    Ready(&'a Paint),
    Shaped {
        outline: Vec<Polyline>,
        centre: Point,
        stops: &'a Stops,
    },
    Tile {
        picture: &'a Picture,
        mirror: (bool, bool),
    },
    Nothing,
}

impl<'a> Sampler<'a> {
    /// `tile` keeps a tiled paint's picture from one call to the next.
    pub fn new(paint: &'a Paint, tile: &'a OnceCell<Option<Picture>>) -> Sampler<'a> {
        match paint {
            Paint::PathGradient {
                outline,
                centre,
                stops,
            } => Sampler::Shaped {
                outline: outline.flatten(OUTLINE_FLATNESS),
                centre: *centre,
                stops,
            },
            Paint::Tile {
                image,
                placement,
                mirror_x,
                mirror_y,
            } => match tile
                .get_or_init(|| Picture::new(image, placement, Crop::default(), Adjust::default()))
            {
                Some(picture) => Sampler::Tile {
                    picture,
                    mirror: (*mirror_x, *mirror_y),
                },
                // A tile with no area paints nothing.
                None => Sampler::Nothing,
            },
            other => Sampler::Ready(other),
        }
    }

    pub fn at(&self, p: Point) -> [f32; 4] {
        match self {
            Sampler::Nothing => [0.0; 4],
            Sampler::Shaped {
                outline,
                centre,
                stops,
            } => between(stops, towards_edge(p, *centre, outline)),
            Sampler::Tile { picture, mirror } => {
                let (u, v) = picture.back.apply(p);
                let fold = |w: f64, mirrored: bool| {
                    let share = w - w.floor();
                    if mirrored && w.floor().rem_euclid(2.0) == 1.0 {
                        1.0 - share
                    } else {
                        share
                    }
                };
                picture.sample(fold(u, mirror.0), fold(v, mirror.1))
            }
            Sampler::Ready(paint) => match paint {
                Paint::Solid(colour) => premultiplied(*colour),
                Paint::Linear { from, to, stops } => {
                    let along = (to.0 - from.0, to.1 - from.1);
                    let length = along.0 * along.0 + along.1 * along.1;
                    let t = ((p.0 - from.0) * along.0 + (p.1 - from.1) * along.1) / length;
                    // A line of no length has only its last colour.
                    between(stops, if length > 0.0 { t } else { 1.0 })
                }
                Paint::Radial {
                    inner,
                    outer,
                    stops,
                } => between(stops, ring(p, inner, outer)),
                Paint::Rect {
                    inner,
                    outer,
                    stops,
                } => between(stops, frame(p, inner, outer)),
                Paint::Pattern {
                    rows,
                    cell,
                    foreground,
                    background,
                } => {
                    let index = |v: f64| (v / cell).floor().rem_euclid(8.0) as usize % 8;
                    let set = rows[index(p.1)] & (0x80 >> index(p.0)) != 0;
                    premultiplied(if set { *foreground } else { *background })
                }
                // Made ready above.
                Paint::PathGradient { .. } | Paint::Tile { .. } => [0.0; 4],
            },
        }
    }
}

/// A picture made ready to be asked for many points: premultiplied, adjusted,
/// and halved until no pixel of the result stands for much more than two of
/// the picture's, so that a small copy of a large photo does not shimmer.
pub(crate) struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
    /// From the space the picture is placed in to the unit square.
    back: Transform,
    crop: Crop,
}

impl Picture {
    /// `across` takes the unit square to device pixels, or for a tile, whose
    /// copies are drawn near their own size, to layer space. None if it has
    /// no area.
    pub fn new(image: &Bitmap, across: &Transform, crop: Crop, adjust: Adjust) -> Option<Picture> {
        let back = geometry::inverse(across)?;
        let mut width = image.width as usize;
        let mut height = image.height as usize;
        let mut pixels: Vec<[f32; 4]> = image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&pixel| adjusted(pixel, adjust))
            .collect();
        let shown = |size: usize, cut: f64| size as f64 * (1.0 - cut).abs();
        loop {
            let halve_x = width > 1
                && shown(width, crop.left + crop.right) >= 2.0 * across.xx.hypot(across.yx);
            let halve_y = height > 1
                && shown(height, crop.top + crop.bottom) >= 2.0 * across.xy.hypot(across.yy);
            if !(halve_x || halve_y) {
                break;
            }
            let (step_x, step_y) = (1 + usize::from(halve_x), 1 + usize::from(halve_y));
            let (small_w, small_h) = (width.div_ceil(step_x), height.div_ceil(step_y));
            let small = (0..small_w * small_h)
                .map(|i| {
                    let (x, y) = (i % small_w * step_x, i / small_w * step_y);
                    let mut sum = [0.0f32; 4];
                    for dy in 0..step_y {
                        for dx in 0..step_x {
                            let from = (y + dy).min(height - 1) * width + (x + dx).min(width - 1);
                            for (total, v) in sum.iter_mut().zip(pixels[from]) {
                                *total += v;
                            }
                        }
                    }
                    sum.map(|v| v / (step_x * step_y) as f32)
                })
                .collect();
            (width, height, pixels) = (small_w, small_h, small);
        }
        Some(Picture {
            width,
            height,
            pixels,
            back,
            crop,
        })
    }

    /// The picture, asked for points of the space `back` takes to the unit
    /// square.
    pub fn placed_by(self, back: Transform) -> Picture {
        Picture { back, ..self }
    }

    /// The colour at a point of the space the picture is placed in.
    pub fn at(&self, p: Point) -> [f32; 4] {
        let (x, y) = self.back.apply(p);
        let u = self.crop.left + x * (1.0 - self.crop.left - self.crop.right);
        let v = self.crop.top + y * (1.0 - self.crop.top - self.crop.bottom);
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return [0.0; 4];
        }
        self.sample(u, v)
    }

    /// Between the four pixels nearest `(u, v)` of the unit square.
    fn sample(&self, u: f64, v: f64) -> [f32; 4] {
        // Only pixels the crop keeps are mixed, so nothing cut away bleeds
        // in at the edge.
        let at = |w: f64, size: usize, cut_low: f64, cut_high: f64| {
            let last = (size - 1) as f64;
            let low = (cut_low * size as f64).floor().clamp(0.0, last);
            let high = (((1.0 - cut_high) * size as f64).ceil() - 1.0).clamp(low, last);
            let w = (w * size as f64 - 0.5).clamp(low, high);
            let first = w.floor() as usize;
            (
                first,
                (first + 1).min(high as usize),
                (w - w.floor()) as f32,
            )
        };
        let (x0, x1, fx) = at(u, self.width, self.crop.left, self.crop.right);
        let (y0, y1, fy) = at(v, self.height, self.crop.top, self.crop.bottom);
        let pixel = |x: usize, y: usize| self.pixels[y * self.width + x];
        let mut out = [0.0; 4];
        for (i, value) in out.iter_mut().enumerate() {
            let top = pixel(x0, y0)[i] * (1.0 - fx) + pixel(x1, y0)[i] * fx;
            let bottom = pixel(x0, y1)[i] * (1.0 - fx) + pixel(x1, y1)[i] * fx;
            *value = top * (1.0 - fy) + bottom * fy;
        }
        out
    }
}

/// A picture's pixel with its adjustments, premultiplied.
fn adjusted(rgba: [u8; 4], adjust: Adjust) -> [f32; 4] {
    let mut colour = [rgba[0], rgba[1], rgba[2]].map(|v| f32::from(v) / 255.0);
    if adjust.grey {
        let grey = colour.iter().zip(LUMA).map(|(v, w)| v * w).sum();
        colour = [grey; 3];
    }
    let (contrast, brightness) = (adjust.contrast as f32, adjust.brightness as f32);
    let colour = colour.map(|v| ((v - 0.5) * (1.0 + contrast) + 0.5 + brightness).clamp(0.0, 1.0));
    let alpha = f32::from(rgba[3]) / 255.0 * (1.0 - adjust.transparency as f32).clamp(0.0, 1.0);
    [
        colour[0] * alpha,
        colour[1] * alpha,
        colour[2] * alpha,
        alpha,
    ]
}
