// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The painter: Skia draws the prepared nodes on the CPU into premultiplied
//! RGBA pixels. Skia is given outlines and decoded pixels, never a font or a
//! file. A group with anything of its own is painted apart and then laid on
//! what is under it.

use kernkraft_fs::Progress;
use skia_safe::{
    canvas::SaveLayerRec, surfaces, AlphaType, BlendMode as SkiaBlend, Canvas, ClipOp, ColorType,
    ImageInfo, Matrix, Paint as SkiaPaint,
};

use crate::brush::{self, Picture};
use crate::effects::Object;
use crate::error::SceneError;
use crate::geometry::{self, Rect, Transform};
use crate::prepare::{self, Node};
use crate::scene::{BlendMode, Layer};

/// The most pixels one picture or effect may take: 8192 squared, which is
/// 256 MiB of finished picture and holds a slide at more than four times a 4K
/// screen.
pub(crate) const MOST_PIXELS: u64 = 1 << 26;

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
pub(crate) struct Region {
    pub x: i64,
    pub y: i64,
    pub width: u32,
    pub height: u32,
}

impl Region {
    /// The whole pixels that hold `r`, which is in pixels.
    pub fn around(r: Rect) -> Result<Region, SceneError> {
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

    pub fn pixels(self) -> usize {
        self.width as usize * self.height as usize
    }
}

/// Paints layers. It draws on the thread that calls it.
#[derive(Debug, Default)]
pub struct Painter;

impl Painter {
    pub fn new() -> Painter {
        Painter
    }

    /// Paints `layer` at `scale` pixels to the layer unit. `cancel` is asked
    /// before each drawing step. `out` holds no picture after an error.
    pub fn paint(
        &mut self,
        layer: &Layer,
        scale: f64,
        out: &mut Pixels,
        cancel: &dyn Progress,
    ) -> Result<(), SceneError> {
        *out = Pixels::default();
        if !(scale.is_finite() && scale > 0.0) {
            return Err(SceneError::BadGeometry);
        }
        let nodes = prepare::prepare(&layer.steps)?;
        let to_pixels = geometry::scaling(scale);
        let whole = Region::around(geometry::mapped(layer.bounds, &to_pixels))?;
        let mut data = vec![0; whole.pixels() * 4];
        if !data.is_empty() {
            let info = ImageInfo::new(
                (whole.width as i32, whole.height as i32),
                ColorType::RGBA8888,
                AlphaType::Premul,
                None,
            );
            let row = whole.width as usize * 4;
            let mut surface = surfaces::wrap_pixels(&info, &mut data, row, None)
                .ok_or(SceneError::Skia("a surface"))?;
            let walk = Walk {
                canvas: surface.canvas(),
                cancel,
            };
            let corner = geometry::moving(-(whole.x as f64), -(whole.y as f64));
            walk.nodes(&nodes, &geometry::then(&to_pixels, &corner))?;
        }
        *out = Pixels {
            left: whole.x,
            top: whole.y,
            width: whole.width,
            height: whole.height,
            data,
        };
        Ok(())
    }
}

pub(crate) fn matrix(t: &Transform) -> Matrix {
    Matrix::new_all(
        t.xx as f32,
        t.xy as f32,
        t.x0 as f32,
        t.yx as f32,
        t.yy as f32,
        t.y0 as f32,
        0.0,
        0.0,
        1.0,
    )
}

fn blending(blend: BlendMode) -> SkiaBlend {
    match blend {
        BlendMode::Normal => SkiaBlend::SrcOver,
        BlendMode::Multiply => SkiaBlend::Multiply,
        BlendMode::Screen => SkiaBlend::Screen,
        BlendMode::Darken => SkiaBlend::Darken,
        BlendMode::Lighten => SkiaBlend::Lighten,
        BlendMode::Overlay => SkiaBlend::Overlay,
    }
}

/// The canvas being painted and who may stop the painting.
pub(crate) struct Walk<'a> {
    pub canvas: &'a Canvas,
    cancel: &'a dyn Progress,
}

impl Walk<'_> {
    pub fn check_cancelled(&self) -> Result<(), SceneError> {
        if self.cancel.is_cancelled() {
            return Err(SceneError::Cancelled);
        }
        Ok(())
    }

    /// Draws with the canvas taking layer space to device pixels by `map`.
    pub fn placed<T>(&self, map: &Transform, draw: impl FnOnce() -> T) -> T {
        self.canvas.save();
        self.canvas.reset_matrix();
        self.canvas.concat(&matrix(map));
        let drawn = draw();
        self.canvas.restore();
        drawn
    }

    /// Draws apart what `draw` draws, then lays it on what is under it as
    /// `paint` says. Lengths in the paint's filters are device pixels.
    pub fn apart(
        &self,
        paint: &SkiaPaint,
        draw: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<(), SceneError> {
        self.canvas.save();
        self.canvas.reset_matrix();
        self.canvas
            .save_layer(&SaveLayerRec::default().paint(paint));
        let drawn = draw();
        self.canvas.restore();
        self.canvas.restore();
        drawn
    }

    /// Draws `nodes`, placed in device pixels by `map`.
    pub fn nodes(&self, nodes: &[Node], map: &Transform) -> Result<(), SceneError> {
        for node in nodes {
            self.check_cancelled()?;
            match node {
                Node::Shape {
                    outlines,
                    paint,
                    tile,
                    bounds,
                } => self.placed(map, || {
                    brush::shape(self, map, outlines, paint, tile, *bounds)
                })?,
                Node::Image {
                    image,
                    placement,
                    crop,
                    adjust,
                    picture,
                    ..
                } => {
                    let ready = match picture.get() {
                        Some(ready) => ready,
                        None => {
                            let made = Picture::new(image, *crop)?;
                            picture.get_or_init(|| made)
                        }
                    };
                    if let Some(picture) = ready {
                        self.placed(map, || picture.draw(self.canvas, placement, *adjust))?;
                    }
                }
                Node::Group {
                    nodes,
                    opacity,
                    blend,
                    clip,
                    effects,
                    bounds,
                } => {
                    let object = Object {
                        nodes,
                        clip: clip.as_ref(),
                        effects,
                    };
                    let plain = effects.is_empty()
                        && clip.is_none()
                        && *opacity >= 1.0
                        && *blend == BlendMode::Normal;
                    if plain {
                        self.nodes(nodes, map)?;
                    } else {
                        let mut paint = SkiaPaint::default();
                        paint.set_alpha_f(*opacity as f32);
                        paint.set_blend_mode(blending(*blend));
                        self.within(*bounds, map, || {
                            self.apart(&paint, || object.paint(self, map))
                        })?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Draws with the canvas cut to the device pixels that hold `bounds`, so
    /// that what is painted apart is no larger than what it can show.
    pub fn within(
        &self,
        bounds: Rect,
        map: &Transform,
        draw: impl FnOnce() -> Result<(), SceneError>,
    ) -> Result<(), SceneError> {
        // One pixel more for what rounding and anti-aliasing can add.
        let held = geometry::grown(geometry::mapped(bounds, map), 1.0);
        self.canvas.save();
        self.canvas.reset_matrix();
        self.canvas.clip_rect(
            skia_safe::Rect::from_xywh(
                held.x.floor() as f32,
                held.y.floor() as f32,
                held.width.ceil() as f32 + 1.0,
                held.height.ceil() as f32 + 1.0,
            ),
            ClipOp::Intersect,
            false,
        );
        let drawn = draw();
        self.canvas.restore();
        drawn
    }

    /// Draws `nodes` cut to `clip`, both placed by `map`.
    pub fn clipped(
        &self,
        nodes: &[Node],
        clip: Option<&skia_safe::Path>,
        map: &Transform,
    ) -> Result<(), SceneError> {
        self.placed(map, || {
            if let Some(clip) = clip {
                self.canvas.clip_path(clip, ClipOp::Intersect, true);
            }
            self.nodes(nodes, map)
        })
    }
}
