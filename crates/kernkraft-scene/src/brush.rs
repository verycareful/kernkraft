// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Paints and pictures as Skia draws them. The two gradients Skia has no
//! shader for are worked out here, a device pixel at a time.

use std::cell::OnceCell;

use skia_safe::{
    color_filters,
    gradient::{self, interpolation, Colors, Gradient, Interpolation},
    images, AlphaType, BlendMode, Canvas, Color, Color4f, ColorType, Data, FilterMode, Image,
    ImageInfo, MipmapMode, Paint as SkiaPaint, Path as SkiaPath, Point as SkiaPoint,
    SamplingOptions, Shader, TileMode,
};

use crate::error::SceneError;
use crate::geometry::{self, Point, Rect, Transform};
use crate::paint::{Paint, Rgba, Space, Stops};
use crate::painter::Region;
use crate::path::Polyline;
use crate::scene::{Adjust, Bitmap, Crop};
use crate::walk::{matrix, Walk};

/// The weights of red, green and blue in a grey of the same lightness
/// (ITU-R BT.709).
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// How far, in layer units, the pieces of a shaped gradient's outline may
/// stray from it: a hundredth of a point shows in no gradient.
const OUTLINE_FLATNESS: f64 = 0.01;

/// The side of a preset pattern, in squares (ECMA-376 Part 1, 20.1.10.51).
const PATTERN_SIDE: usize = 8;

fn colour(c: Rgba) -> Color {
    Color::from_argb(c.a, c.r, c.g, c.b)
}

/// Fills what any of `outlines` covers with `paint`. The canvas is placed by
/// `map`, and `tile` keeps a repeated picture from one call to the next.
pub(crate) fn shape(
    walk: &Walk<'_>,
    map: &Transform,
    outlines: &[SkiaPath],
    paint: &Paint,
    tile: &OnceCell<Option<Image>>,
    bounds: Rect,
) -> Result<(), SceneError> {
    let Some(mut brush) = brush(walk, map, paint, tile, bounds)? else {
        return Ok(());
    };
    brush.set_anti_alias(true);
    if let [outline] = outlines {
        walk.canvas.draw_path(outline, &brush);
        return Ok(());
    }
    // The parts of a line overlap: their union is painted once, so that a
    // see-through paint is no darker where they meet.
    walk.within(bounds, map, || {
        walk.apart(&SkiaPaint::default(), || {
            walk.placed(map, || {
                let mut cover = SkiaPaint::default();
                cover.set_anti_alias(true);
                for outline in outlines {
                    walk.canvas.draw_path(outline, &cover);
                }
                brush.set_blend_mode(BlendMode::SrcIn);
                walk.canvas.draw_paint(&brush);
            });
            Ok(())
        })
    })
}

/// Draws each outline, placed by its own map, in `solid`.
pub(crate) fn letters(canvas: &Canvas, glyphs: &[(SkiaPath, Transform)], solid: Rgba) {
    let mut brush = SkiaPaint::default();
    brush.set_anti_alias(true);
    brush.set_color(colour(solid));
    for (path, place) in glyphs {
        canvas.save();
        canvas.concat(&matrix(place));
        canvas.draw_path(path, &brush);
        canvas.restore();
    }
}

/// What fills with `paint`, or none where it paints nothing.
fn brush(
    walk: &Walk<'_>,
    map: &Transform,
    paint: &Paint,
    tile: &OnceCell<Option<Image>>,
    bounds: Rect,
) -> Result<Option<SkiaPaint>, SceneError> {
    let canvas = walk.canvas;
    let mut brush = SkiaPaint::default();
    let shader = match paint {
        Paint::Solid(solid) => {
            brush.set_color(colour(*solid));
            return Ok(Some(brush));
        }
        Paint::Linear { from, to, stops } => {
            // A line of no length has only its last colour.
            if from == to {
                return Ok(last(stops));
            }
            let ends = (point(*from), point(*to));
            ramp(stops, |g| gradient::shaders::linear_gradient(ends, g, None))?
        }
        Paint::Radial {
            inner,
            outer,
            stops,
        } => return rings(inner, outer, stops),
        Paint::Rect {
            inner,
            outer,
            stops,
        } => computed(canvas, map, bounds, |p| {
            between(stops, frame(p, inner, outer))
        })?,
        Paint::PathGradient {
            outline,
            centre,
            stops,
        } => {
            let outline = outline.flatten(OUTLINE_FLATNESS);
            computed(canvas, map, bounds, |p| {
                between(stops, towards_edge(p, *centre, &outline))
            })?
        }
        Paint::Pattern {
            rows,
            cell,
            foreground,
            background,
        } => {
            if !cell.is_finite() || *cell <= 0.0 {
                return Ok(None);
            }
            let image = tile.get_or_init(|| pattern(rows, *foreground, *background));
            let Some(image) = image else {
                return Err(SceneError::Skia("a pattern"));
            };
            repeated(image, &geometry::scaling(*cell), (false, false), false)?
        }
        Paint::Tile {
            image,
            placement,
            mirror_x,
            mirror_y,
        } => {
            if image.rgba.len() as u64 != u64::from(image.width) * u64::from(image.height) * 4 {
                return Err(SceneError::BadGeometry);
            }
            // A tile with no area paints nothing.
            if image.width == 0 || image.height == 0 || geometry::inverse(placement).is_none() {
                return Ok(None);
            }
            let kept = match tile.get() {
                Some(kept) => kept,
                None => {
                    let made = walk.tile(image)?;
                    tile.get_or_init(|| Some(made))
                }
            };
            let Some(picture) = kept else {
                return Err(SceneError::Skia("a picture"));
            };
            let size = Transform {
                xx: 1.0 / f64::from(image.width),
                yy: 1.0 / f64::from(image.height),
                ..Transform::default()
            };
            let local = geometry::then(&size, placement);
            repeated(picture, &local, (*mirror_x, *mirror_y), true)?
        }
    };
    match shader {
        None => Ok(None),
        Some(shader) => {
            brush.set_shader(shader);
            Ok(Some(brush))
        }
    }
}

fn point(p: Point) -> SkiaPoint {
    SkiaPoint::new(p.0 as f32, p.1 as f32)
}

/// The last colour alone, which paints what lies past a gradient's end.
fn last(stops: &Stops) -> Option<SkiaPaint> {
    let &(_, end) = stops.list.last()?;
    let mut brush = SkiaPaint::default();
    brush.set_color(colour(end));
    Some(brush)
}

/// The gradient `make` builds from the stops, or none for no stops.
fn ramp(
    stops: &Stops,
    make: impl FnOnce(&Gradient<'_>) -> Option<Shader>,
) -> Result<Option<Shader>, SceneError> {
    if stops.list.is_empty() {
        return Ok(None);
    }
    let colours: Vec<Color4f> = stops
        .list
        .iter()
        .map(|&(_, c)| Color4f::from(colour(c)))
        .collect();
    let places: Vec<f32> = stops.list.iter().map(|&(at, _)| at as f32).collect();
    let mixed = Interpolation {
        color_space: match stops.space {
            Space::Srgb => interpolation::ColorSpace::Destination,
            Space::Linear => interpolation::ColorSpace::SRGBLinear,
        },
        ..Interpolation::default()
    };
    let colours = Colors::new(&colours, Some(&places), TileMode::Clamp, None);
    make(&Gradient::new(colours, mixed))
        .map(Some)
        .ok_or(SceneError::BadGeometry)
}

/// Rings from the ellipse inside `inner` out to the one inside `outer`, drawn
/// where the outer ellipse is the unit circle. The inner one is taken as a
/// circle there, which it is when the two have the same shape.
fn rings(inner: &Rect, outer: &Rect, stops: &Stops) -> Result<Option<SkiaPaint>, SceneError> {
    let half = (outer.width / 2.0, outer.height / 2.0);
    if half.0 <= 0.0 || half.1 <= 0.0 {
        return Ok(last(stops));
    }
    let middle = centre(outer);
    let start = centre(inner);
    let start = ((start.0 - middle.0) / half.0, (start.1 - middle.1) / half.1);
    let radius = (inner.width / outer.width + inner.height / outer.height) / 2.0;
    // The inner circle reaches the outer: no rings lie between them.
    if start.0.hypot(start.1) + radius >= 1.0 {
        return Ok(last(stops));
    }
    let local = matrix(&Transform {
        xx: half.0,
        yy: half.1,
        x0: middle.0,
        y0: middle.1,
        ..Transform::default()
    });
    let shader = ramp(stops, |g| {
        gradient::shaders::two_point_conical_gradient(
            (point(start), radius as f32),
            (SkiaPoint::new(0.0, 0.0), 1.0),
            g,
            &local,
        )
    })?;
    Ok(shader.map(|shader| {
        let mut brush = SkiaPaint::default();
        brush.set_shader(shader);
        brush
    }))
}

fn centre(r: &Rect) -> Point {
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

/// A shader of the colour `colour` gives at the middle of each device pixel of
/// `bounds` that can show.
fn computed(
    canvas: &Canvas,
    map: &Transform,
    bounds: Rect,
    colour: impl Fn(Point) -> [f32; 4],
) -> Result<Option<Shader>, SceneError> {
    // A map that flattens the plane covers no area.
    let Some(back) = geometry::inverse(map) else {
        return Ok(None);
    };
    let Some(clip) = canvas.local_clip_bounds() else {
        return Ok(None);
    };
    let clip = Rect {
        x: f64::from(clip.left),
        y: f64::from(clip.top),
        width: f64::from(clip.width()),
        height: f64::from(clip.height()),
    };
    let Some(shown) = geometry::overlap(bounds, clip) else {
        return Ok(None);
    };
    // One pixel more on each side for what anti-aliasing adds.
    let region = Region::around(geometry::grown(geometry::mapped(shown, map), 1.0))?;
    let width = region.width as usize;
    let mut bytes = Vec::with_capacity(region.pixels() * 4);
    for index in 0..region.pixels() {
        let middle = (
            (region.x + (index % width) as i64) as f64 + 0.5,
            (region.y + (index / width) as i64) as f64 + 0.5,
        );
        bytes.extend(
            colour(back.apply(middle)).map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8),
        );
    }
    let image = raster(region.width, region.height, AlphaType::Premul, &bytes)
        .ok_or(SceneError::Skia("a gradient"))?;
    let corner = geometry::moving(region.x as f64, region.y as f64);
    let local = matrix(&geometry::then(&corner, &back));
    image
        .to_shader(
            (TileMode::Clamp, TileMode::Clamp),
            SamplingOptions::default(),
            &local,
        )
        .map(Some)
        .ok_or(SceneError::Skia("a gradient"))
}

/// An image of RGBA bytes, copied.
fn raster(width: u32, height: u32, alpha: AlphaType, rgba: &[u8]) -> Option<Image> {
    let info = ImageInfo::new(
        (i32::try_from(width).ok()?, i32::try_from(height).ok()?),
        ColorType::RGBA8888,
        alpha,
        None,
    );
    images::raster_from_data(&info, Data::new_copy(rgba), width as usize * 4)
}

/// A tiled fill's picture, with the copies of it halved ahead.
pub(crate) fn tile(bitmap: &Bitmap) -> Option<Image> {
    raster(
        bitmap.width,
        bitmap.height,
        AlphaType::Unpremul,
        &bitmap.rgba,
    )?
    .with_default_mipmaps()
}

fn pattern(rows: &[u8; PATTERN_SIDE], foreground: Rgba, background: Rgba) -> Option<Image> {
    let mut bytes = Vec::with_capacity(PATTERN_SIDE * PATTERN_SIDE * 4);
    for row in rows {
        for column in 0..PATTERN_SIDE {
            let set = row & (0x80 >> column) != 0;
            let c = if set { foreground } else { background };
            bytes.extend([c.r, c.g, c.b, c.a]);
        }
    }
    let side = PATTERN_SIDE as u32;
    raster(side, side, AlphaType::Unpremul, &bytes)
}

/// How a picture drawn smaller than it is takes its pixels: from the copies of
/// it halved ahead, so that it does not shimmer.
fn smooth() -> SamplingOptions {
    SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear)
}

/// Copies of `image` without end; `local` takes its pixels to layer space.
fn repeated(
    image: &Image,
    local: &Transform,
    mirror: (bool, bool),
    filtered: bool,
) -> Result<Option<Shader>, SceneError> {
    let mode = |mirrored| {
        if mirrored {
            TileMode::Mirror
        } else {
            TileMode::Repeat
        }
    };
    let sampling = if filtered {
        smooth()
    } else {
        SamplingOptions::default()
    };
    image
        .to_shader((mode(mirror.0), mode(mirror.1)), sampling, &matrix(local))
        .map(Some)
        .ok_or(SceneError::BadGeometry)
}

/// The whole pixels a crop keeps of a picture, and where they stand.
pub(crate) struct Kept {
    pub width: u32,
    pub height: u32,
    /// Straight, not premultiplied.
    pub rgba: Vec<u8>,
    /// From the kept pixels to the unit square the picture is placed by.
    pub local: Transform,
    /// The part of the unit square the picture covers.
    pub shown: Rect,
}

impl Kept {
    /// None if the crop leaves nothing to show.
    pub fn of(bitmap: &Bitmap, crop: Crop) -> Option<Kept> {
        // Along one side: the first and past the last pixel kept, the map
        // from the kept pixels to the unit square, and the part covered.
        let side = |size: u32, low: f64, high: f64| {
            let across = 1.0 - low - high;
            if across == 0.0 {
                return None;
            }
            let size = f64::from(size);
            let first = (low.min(1.0 - high) * size).floor().clamp(0.0, size - 1.0);
            let past = (low.max(1.0 - high) * size).ceil().clamp(first + 1.0, size);
            let (a, b) = (-low / across, (1.0 - low) / across);
            let (from, to) = (a.min(b).max(0.0), a.max(b).min(1.0));
            (from < to).then(|| {
                let scale = 1.0 / (size * across);
                let start = (first / size - low) / across;
                (first as usize..past as usize, scale, start, from, to)
            })
        };
        let (Some((columns, xx, x0, left, right)), Some((rows, yy, y0, top, bottom))) = (
            side(bitmap.width, crop.left, crop.right),
            side(bitmap.height, crop.top, crop.bottom),
        ) else {
            return None;
        };
        let stride = bitmap.width as usize * 4;
        let rgba: Vec<u8> = rows
            .clone()
            .flat_map(|y| {
                &bitmap.rgba[y * stride + columns.start * 4..y * stride + columns.end * 4]
            })
            .copied()
            .collect();
        Some(Kept {
            width: columns.len() as u32,
            height: rows.len() as u32,
            rgba,
            local: Transform {
                xx,
                x0,
                yy,
                y0,
                ..Transform::default()
            },
            shown: Rect {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            },
        })
    }
}

/// The pixels of a picture that its crop keeps, ready to be drawn.
pub(crate) struct Picture {
    image: Image,
    /// From the image's pixels to the unit square the picture is placed by.
    local: Transform,
    /// The part of the unit square the picture covers.
    shown: Rect,
}

impl Picture {
    /// None if the crop leaves nothing to show.
    pub fn new(bitmap: &Bitmap, crop: Crop) -> Result<Option<Picture>, SceneError> {
        let Some(kept) = Kept::of(bitmap, crop) else {
            return Ok(None);
        };
        let image = raster(kept.width, kept.height, AlphaType::Unpremul, &kept.rgba)
            .and_then(|image| image.with_default_mipmaps())
            .ok_or(SceneError::Skia("a picture"))?;
        Ok(Some(Picture {
            image,
            local: kept.local,
            shown: kept.shown,
        }))
    }

    /// The pixels across and down that are drawn from.
    pub fn size(&self) -> (u32, u32) {
        let side = |length: i32| u32::try_from(length).unwrap_or(0);
        (side(self.image.width()), side(self.image.height()))
    }

    /// Draws the picture with `placement` taking the unit square to layer
    /// space, on a canvas that draws layer space.
    pub fn draw(
        &self,
        canvas: &Canvas,
        placement: &Transform,
        adjust: Adjust,
    ) -> Result<(), SceneError> {
        let shader = self
            .image
            .to_shader(
                (TileMode::Clamp, TileMode::Clamp),
                smooth(),
                &matrix(&self.local),
            )
            .ok_or(SceneError::BadGeometry)?;
        let mut brush = SkiaPaint::default();
        brush.set_anti_alias(true);
        brush.set_shader(shader);
        if adjust != Adjust::default() {
            brush.set_color_filter(adjusting(adjust));
        }
        canvas.save();
        canvas.concat(&matrix(placement));
        let s = self.shown;
        canvas.draw_rect(
            skia_safe::Rect::from_xywh(s.x as f32, s.y as f32, s.width as f32, s.height as f32),
            &brush,
        );
        canvas.restore();
        Ok(())
    }
}

/// A picture's adjustments as one map of its straight colours.
fn adjusting(adjust: Adjust) -> skia_safe::ColorFilter {
    color_filters::matrix_row_major(&adjustment(adjust), None)
}

/// The adjustments' colour matrix: four rows of five, the last of each added.
pub(crate) fn adjustment(adjust: Adjust) -> [f32; 20] {
    let gain = 1.0 + adjust.contrast as f32;
    let shift = adjust.brightness as f32 - adjust.contrast as f32 / 2.0;
    let keep = (1.0 - adjust.transparency as f32).clamp(0.0, 1.0);
    let mut matrix = [0.0f32; 20];
    for (channel, row) in matrix.chunks_mut(5).take(3).enumerate() {
        for (from, value) in row.iter_mut().take(3).enumerate() {
            let share = if adjust.grey {
                LUMA[from]
            } else {
                f32::from(u8::from(from == channel))
            };
            *value = share * gain;
        }
        row[4] = shift;
    }
    matrix[18] = keep;
    matrix
}

/// The colour a share `t` of the way along the stops, premultiplied.
pub(crate) fn between(stops: &Stops, t: f64) -> [f32; 4] {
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

fn premultiplied(colour: Rgba) -> [f32; 4] {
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
