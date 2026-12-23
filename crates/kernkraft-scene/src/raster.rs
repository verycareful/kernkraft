// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The painter. A layer is painted a tile at a time into premultiplied
//! colours; a group with anything of its own is painted apart, far enough
//! past the tile for its effects, and then laid on what is under it.

use kernkraft_fs::Progress;
use tiny_skia::{Mask, Transform as SkiaTransform};

use crate::blur::blur;
use crate::error::SceneError;
use crate::geometry::{self, Rect, Transform};
use crate::prepare::{self, cast_map, Node, Outlined};
use crate::sample::{Picture, Sampler};
use crate::scene::{BlendMode, Effect, Fade, Layer};
use crate::Rgba;

/// The side of the square a picture is painted in at a time.
pub const TILE: u32 = 256;

/// The most pixels one buffer may hold: 8192 squared, which is 256 MiB of
/// finished picture and holds a slide at more than four times a 4K screen.
const MOST_PIXELS: u64 = 1 << 26;

/// A painted picture: premultiplied RGBA, rows from the top, with the pixel of
/// the scaled layer space its first pixel is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pixels {
    pub left: i64,
    pub top: i64,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// A rectangle of device pixels.
#[derive(Debug, Clone, Copy)]
struct Region {
    x: i64,
    y: i64,
    width: u32,
    height: u32,
}

impl Region {
    /// The whole pixels that hold `r`, which is in pixels.
    fn around(r: Rect) -> Result<Region, SceneError> {
        let (x, y) = (r.x.floor(), r.y.floor());
        let width = (r.x + r.width).ceil() - x;
        let height = (r.y + r.height).ceil() - y;
        let most = MOST_PIXELS as f64;
        if !(width * height <= most && width <= most && height <= most) {
            return Err(SceneError::TooLarge);
        }
        Ok(Region {
            x: x as i64,
            y: y as i64,
            width: width as u32,
            height: height as u32,
        })
    }

    fn grown(self, by: u32) -> Result<Region, SceneError> {
        Region::around(geometry::grown(self.rect(), f64::from(by)))
    }

    fn rect(self) -> Rect {
        Rect {
            x: self.x as f64,
            y: self.y as f64,
            width: f64::from(self.width),
            height: f64::from(self.height),
        }
    }

    fn pixels(self) -> usize {
        self.width as usize * self.height as usize
    }
}

/// Premultiplied colours of a region.
struct Buffer {
    region: Region,
    pixels: Vec<[f32; 4]>,
}

impl Buffer {
    fn new(region: Region) -> Buffer {
        Buffer {
            region,
            pixels: vec![[0.0; 4]; region.pixels()],
        }
    }

    fn blur(&mut self, reach: u32) {
        blur(&mut self.pixels, self.region.width as usize, reach as usize);
    }

    /// The point of the device space at the middle of pixel `index`.
    fn middle(&self, index: usize) -> (f64, f64) {
        let width = self.region.width as usize;
        (
            (self.region.x + (index % width) as i64) as f64 + 0.5,
            (self.region.y + (index / width) as i64) as f64 + 0.5,
        )
    }

    /// Lays `source` over this buffer where the two regions meet.
    fn lay(&mut self, source: &Buffer, opacity: f32, blend: BlendMode) {
        let (to, from) = (self.region, source.region);
        let left = to.x.max(from.x);
        let right = (to.x + i64::from(to.width)).min(from.x + i64::from(from.width));
        let top = to.y.max(from.y);
        let bottom = (to.y + i64::from(to.height)).min(from.y + i64::from(from.height));
        for y in top..bottom {
            for x in left..right {
                let i = (y - to.y) as usize * to.width as usize + (x - to.x) as usize;
                let j = (y - from.y) as usize * from.width as usize + (x - from.x) as usize;
                let colour = source.pixels[j].map(|v| v * opacity);
                self.pixels[i] = composite(colour, self.pixels[i], blend);
            }
        }
    }
}

/// `source` over `under`, mixed as `blend` says where both are (the W3C
/// Compositing formula).
fn composite(source: [f32; 4], under: [f32; 4], blend: BlendMode) -> [f32; 4] {
    let (above, below) = (source[3], under[3]);
    if above <= 0.0 {
        return under;
    }
    let mut out = [0.0; 4];
    out[3] = above + below * (1.0 - above);
    for i in 0..3 {
        out[i] = if blend == BlendMode::Normal || below <= 0.0 {
            source[i] + under[i] * (1.0 - above)
        } else {
            let (s, b) = (source[i] / above, under[i] / below);
            let mixed = match blend {
                BlendMode::Normal => s,
                BlendMode::Multiply => s * b,
                BlendMode::Screen => s + b - s * b,
                BlendMode::Darken => s.min(b),
                BlendMode::Lighten => s.max(b),
                BlendMode::Overlay if b <= 0.5 => 2.0 * s * b,
                BlendMode::Overlay => 1.0 - 2.0 * (1.0 - s) * (1.0 - b),
            };
            source[i] * (1.0 - below) + under[i] * (1.0 - above) + above * below * mixed
        };
    }
    out
}

/// Paints `layer` at `scale` pixels to the layer unit.
pub fn paint(
    layer: &Layer,
    scale: f64,
    out: &mut Pixels,
    cancel: &dyn Progress,
) -> Result<(), SceneError> {
    if !(scale.is_finite() && scale > 0.0) {
        return Err(SceneError::BadGeometry);
    }
    let nodes = prepare::prepare(&layer.steps)?;
    let to_pixels = geometry::scaling(scale);
    let whole = Region::around(geometry::mapped(layer.bounds, &to_pixels))?;
    *out = Pixels {
        left: whole.x,
        top: whole.y,
        width: whole.width,
        height: whole.height,
        data: vec![0; whole.pixels() * 4],
    };
    for top in (0..whole.height).step_by(TILE as usize) {
        for left in (0..whole.width).step_by(TILE as usize) {
            if cancel.is_cancelled() {
                return Err(SceneError::Cancelled);
            }
            let mut tile = Buffer::new(Region {
                x: whole.x + i64::from(left),
                y: whole.y + i64::from(top),
                width: TILE.min(whole.width - left),
                height: TILE.min(whole.height - top),
            });
            render(&nodes, &to_pixels, &mut tile)?;
            for (index, pixel) in tile.pixels.iter().enumerate() {
                let row = top as usize + index / tile.region.width as usize;
                let column = left as usize + index % tile.region.width as usize;
                let at = (row * whole.width as usize + column) * 4;
                let bytes = pixel.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
                out.data[at..at + 4].copy_from_slice(&bytes);
            }
        }
    }
    Ok(())
}

/// Draws `nodes`, placed in device pixels by `map`, into `buffer`.
fn render(nodes: &[Node], map: &Transform, buffer: &mut Buffer) -> Result<(), SceneError> {
    for node in nodes {
        // One pixel more for what rounding and anti-aliasing can add.
        let reach = geometry::grown(geometry::mapped(node.bounds(), map), 1.0);
        if geometry::overlap(reach, buffer.region.rect()).is_none() {
            continue;
        }
        match node {
            Node::Shape {
                outlines,
                paint,
                tile,
                ..
            } => {
                let coverage = coverage(outlines, map, buffer.region)?;
                let sampler = Sampler::new(paint, tile);
                fill(buffer, map, &coverage, |point| sampler.at(point));
            }
            Node::Image {
                image,
                placement,
                crop,
                adjust,
                picture,
                ..
            } => {
                let outline = crate::Path::rect(Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                })
                .mapped(|p| placement.apply(p));
                let Some(path) = prepare::skia(&outline) else {
                    continue;
                };
                let rule = tiny_skia::FillRule::Winding;
                let coverage = coverage(&[Outlined { path, rule }], map, buffer.region)?;
                let picture = picture.get_or_init(|| {
                    // Halved by the size on screen, drawn from layer space.
                    let across = geometry::then(placement, map);
                    let drawn = Picture::new(image, &across, *crop, *adjust)?;
                    Some(drawn.placed_by(geometry::inverse(placement)?))
                });
                if let Some(picture) = picture {
                    fill(buffer, map, &coverage, |point| picture.at(point));
                }
            }
            Node::Group {
                nodes,
                opacity,
                blend,
                clip,
                effects,
                ..
            } => {
                let plain = effects.is_empty()
                    && clip.is_none()
                    && *opacity >= 1.0
                    && *blend == BlendMode::Normal;
                if plain {
                    render(nodes, map, buffer)?;
                } else {
                    let apart = Apart {
                        nodes,
                        clip: clip.as_ref(),
                        effects,
                        map,
                    };
                    let group = apart.painted(buffer.region)?;
                    buffer.lay(&group, *opacity as f32, *blend);
                }
            }
        }
    }
    Ok(())
}

/// How much of each pixel of `region` any of the outlines covers.
fn coverage(outlines: &[Outlined], map: &Transform, region: Region) -> Result<Vec<u8>, SceneError> {
    let to = SkiaTransform::from_row(
        map.xx as f32,
        map.yx as f32,
        map.xy as f32,
        map.yy as f32,
        (map.x0 - region.x as f64) as f32,
        (map.y0 - region.y as f64) as f32,
    );
    let mut union = vec![0u8; region.pixels()];
    for outline in outlines {
        let mut mask = Mask::new(region.width, region.height).ok_or(SceneError::TooLarge)?;
        mask.fill_path(&outline.path, outline.rule, true, to);
        for (all, &one) in union.iter_mut().zip(mask.data()) {
            *all = (*all).max(one);
        }
    }
    Ok(union)
}

/// Lays the colour `colour` gives each covered point of layer space.
fn fill(
    buffer: &mut Buffer,
    map: &Transform,
    coverage: &[u8],
    colour: impl Fn((f64, f64)) -> [f32; 4],
) {
    // A map that flattens the plane covers no area.
    let Some(back) = geometry::inverse(map) else {
        return;
    };
    for (index, &covered) in coverage.iter().enumerate() {
        if covered == 0 {
            continue;
        }
        let share = f32::from(covered) / 255.0;
        let source = colour(back.apply(buffer.middle(index))).map(|v| v * share);
        buffer.pixels[index] = composite(source, buffer.pixels[index], BlendMode::Normal);
    }
}

/// A group that is painted apart.
struct Apart<'a> {
    nodes: &'a [Node],
    clip: Option<&'a Outlined>,
    effects: &'a [Effect],
    map: &'a Transform,
}

impl Apart<'_> {
    /// The pixels a radius in layer units reaches.
    fn pixels(&self, radius: f64) -> Result<u32, SceneError> {
        let scale = self.map.xx.hypot(self.map.yx);
        let reach = (radius.max(0.0) * scale).floor();
        if reach * reach > MOST_PIXELS as f64 {
            return Err(SceneError::TooLarge);
        }
        Ok(reach as u32)
    }

    /// The group itself, with its clip, blur and soft edge, placed by `map`:
    /// what its shadows and reflections are copies of.
    fn object(&self, map: &Transform, region: Region) -> Result<Buffer, SceneError> {
        let mut object = Buffer::new(region);
        render(self.nodes, map, &mut object)?;
        if let Some(clip) = self.clip {
            let inside = coverage(std::slice::from_ref(clip), map, region)?;
            for (pixel, &covered) in object.pixels.iter_mut().zip(&inside) {
                *pixel = pixel.map(|v| v * f32::from(covered) / 255.0);
            }
        }
        for effect in self.effects {
            if let Effect::Blur { radius } = *effect {
                object.blur(self.pixels(radius)?);
            }
        }
        for effect in self.effects {
            if let Effect::SoftEdge { radius } = *effect {
                soften(&mut object, self.pixels(radius)?);
            }
        }
        Ok(object)
    }

    fn painted(&self, shown: Region) -> Result<Buffer, SceneError> {
        let (mut own, mut cast) = (0u32, 0u32);
        for effect in self.effects {
            match *effect {
                Effect::Blur { radius } | Effect::SoftEdge { radius } => {
                    own = own.saturating_add(self.pixels(radius)?);
                }
                Effect::OuterShadow { blur, .. }
                | Effect::InnerShadow { blur, .. }
                | Effect::Reflection { blur, .. } => cast = cast.max(self.pixels(blur)?),
                Effect::Glow { radius, .. } => cast = cast.max(self.pixels(radius)?),
            }
        }
        let region = shown.grown(own.saturating_add(cast))?;
        let object = self.object(self.map, region)?;
        let mut all = Buffer::new(region);
        // Where a copy of the object goes: moved in layer space, then placed.
        let placed = |transform: &Transform, distance, direction| {
            geometry::then(&cast_map(transform, distance, direction), self.map)
        };
        for effect in self.effects {
            match *effect {
                Effect::OuterShadow {
                    blur,
                    distance,
                    direction,
                    colour,
                    transform,
                } => {
                    let map = placed(&transform, distance, direction);
                    let mut shadow = self.object(&map, region)?;
                    tint(&mut shadow, colour, 1.0);
                    shadow.blur(self.pixels(blur)?);
                    all.lay(&shadow, 1.0, BlendMode::Normal);
                }
                Effect::Glow { radius, colour } => {
                    let mut glow = Buffer {
                        region,
                        pixels: object.pixels.clone(),
                    };
                    glow.blur(self.pixels(radius)?);
                    // Twice the blurred cover: full at the edge, where the
                    // blur holds half.
                    tint(&mut glow, colour, 2.0);
                    all.lay(&glow, 1.0, BlendMode::Normal);
                }
                Effect::Reflection {
                    blur,
                    distance,
                    direction,
                    transform,
                    fade,
                } => {
                    let map = placed(&transform, distance, direction);
                    let mut image = self.object(&map, region)?;
                    faded(&mut image, self.map, &fade);
                    image.blur(self.pixels(blur)?);
                    all.lay(&image, 1.0, BlendMode::Normal);
                }
                _ => {}
            }
        }
        all.lay(&object, 1.0, BlendMode::Normal);
        for effect in self.effects {
            if let Effect::InnerShadow {
                blur,
                distance,
                direction,
                colour,
            } = *effect
            {
                let map = placed(&Transform::default(), distance, direction);
                let mut shade = self.object(&map, region)?;
                for pixel in &mut shade.pixels {
                    *pixel = [1.0 - pixel[3]; 4];
                }
                tint(&mut shade, colour, 1.0);
                shade.blur(self.pixels(blur)?);
                for ((under, shade), object) in
                    all.pixels.iter_mut().zip(&shade.pixels).zip(&object.pixels)
                {
                    // Only on the object, which keeps its own opacity.
                    let inside = object[3];
                    for i in 0..3 {
                        under[i] =
                            under[i] * (1.0 - shade[3] * inside) + shade[i] * inside * under[3];
                    }
                }
            }
        }
        Ok(all)
    }
}

/// Turns a picture into its cover, times `gain`, in one colour.
fn tint(buffer: &mut Buffer, colour: Rgba, gain: f32) {
    let flat = crate::sample::premultiplied(colour);
    for pixel in &mut buffer.pixels {
        let cover = (pixel[3] * gain).clamp(0.0, 1.0);
        *pixel = flat.map(|v| v * cover);
    }
}

/// Fades the picture in from its edge over `reach` pixels: none of it is left
/// where the blurred cover is a half or less, and all of it that far inside.
fn soften(buffer: &mut Buffer, reach: u32) {
    if reach == 0 {
        return;
    }
    let mut blurred = Buffer {
        region: buffer.region,
        pixels: buffer.pixels.clone(),
    };
    blurred.blur(reach);
    for (pixel, around) in buffer.pixels.iter_mut().zip(&blurred.pixels) {
        if pixel[3] > 0.0 {
            // The blurred cover as a share of the pixel's own.
            let cover = (around[3] / pixel[3]).clamp(0.0, 1.0);
            let keep = (2.0 * cover - 1.0).max(0.0);
            *pixel = pixel.map(|v| v * keep);
        }
    }
}

/// Fades a reflection along its line, which is in layer space.
fn faded(buffer: &mut Buffer, map: &Transform, fade: &Fade) {
    let Some(back) = geometry::inverse(map) else {
        return;
    };
    let along = (fade.to.0 - fade.from.0, fade.to.1 - fade.from.1);
    let length = along.0 * along.0 + along.1 * along.1;
    for index in 0..buffer.pixels.len() {
        let (x, y) = back.apply(buffer.middle(index));
        let t = if length > 0.0 {
            ((x - fade.from.0) * along.0 + (y - fade.from.1) * along.1) / length
        } else {
            0.0
        };
        let share = if fade.end > fade.start {
            ((t - fade.start) / (fade.end - fade.start)).clamp(0.0, 1.0)
        } else {
            f64::from(u8::from(t >= fade.start))
        };
        let alpha = (fade.start_alpha + (fade.end_alpha - fade.start_alpha) * share) as f32;
        buffer.pixels[index] = buffer.pixels[index].map(|v| v * alpha.clamp(0.0, 1.0));
    }
}
