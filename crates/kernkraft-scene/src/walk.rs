// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Draws the prepared nodes on a Skia canvas, on the CPU's or the GPU's. Skia
//! is given outlines and decoded pixels, never a font or a file. A group with
//! anything of its own is painted apart and then laid on what is under it.

use std::cell::RefCell;

use kernkraft_fs::Progress;
use skia_safe::{
    canvas::SaveLayerRec, surfaces, AlphaType, BlendMode as SkiaBlend, Canvas, ClipOp, ColorType,
    ImageInfo, Matrix, Paint as SkiaPaint,
};

use crate::brush;
use crate::effects::Object;
use crate::error::SceneError;
use crate::geometry::{self, Rect, Transform};
use crate::paint::Paint;
use crate::painter::Region;
use crate::prepare::Node;
use crate::scene::BlendMode;
use crate::store::Store;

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

/// The pixels of a picture Skia draws on the CPU or reads back from the GPU:
/// premultiplied RGBA.
pub(crate) fn pixels_info(width: u32, height: u32) -> ImageInfo {
    ImageInfo::new(
        (width as i32, height as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    )
}

/// The whole device pixels that what lies in `bounds`, placed by `map`, is
/// cut to.
fn held(bounds: Rect, map: &Transform) -> Rect {
    // One pixel more for what rounding and anti-aliasing can add.
    let held = geometry::grown(geometry::mapped(bounds, map), 1.0);
    Rect {
        x: held.x.floor(),
        y: held.y.floor(),
        width: held.width.ceil() + 1.0,
        height: held.height.ceil() + 1.0,
    }
}

/// The canvas being painted and who may stop the painting.
pub(crate) struct Walk<'a> {
    pub canvas: &'a Canvas,
    pub cancel: &'a dyn Progress,
    /// The longest side of a picture the canvas can draw: the GPU's largest
    /// texture. None on the CPU, which draws any.
    pub longest: Option<i32>,
    /// Where pictures are kept from one painting to the next, on a canvas
    /// that can draw what was kept.
    pub store: Option<&'a RefCell<Store>>,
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
                } => {
                    let draw = |walk: &Walk<'_>, map: &Transform| {
                        walk.placed(map, || {
                            brush::shape(walk, map, outlines, paint, tile, *bounds)
                        })
                    };
                    match paint {
                        Paint::Tile { image, .. } if self.too_long(image.width, image.height) => {
                            self.on_cpu(*bounds, map, draw)?;
                        }
                        _ => draw(self, map)?,
                    }
                }
                Node::Glyphs { glyphs, colour, .. } => {
                    self.placed(map, || brush::letters(self.canvas, glyphs, *colour));
                }
                Node::Image {
                    image,
                    placement,
                    crop,
                    adjust,
                    picture,
                    bounds,
                } => {
                    let ready = match picture.get() {
                        Some(ready) => ready,
                        None => {
                            let made = self.decoded(image, *crop)?;
                            picture.get_or_init(|| made)
                        }
                    };
                    if let Some(picture) = ready.as_ref() {
                        let draw = |walk: &Walk<'_>, map: &Transform| {
                            walk.placed(map, || picture.draw(walk.canvas, placement, *adjust))
                        };
                        let (width, height) = picture.size();
                        if self.too_long(width, height) {
                            self.on_cpu(*bounds, map, draw)?;
                        } else {
                            draw(self, map)?;
                        }
                    }
                }
                Node::Group {
                    nodes,
                    opacity,
                    blend,
                    clip,
                    effects,
                    bare,
                    object: extent,
                    content,
                    bounds,
                } => {
                    let object = Object {
                        nodes,
                        clip: clip.as_ref(),
                        effects,
                        extent: *extent,
                        content: content.as_deref(),
                        bare: *bare,
                    };
                    let plain = !*bare
                        && effects.is_empty()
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

    pub fn too_long(&self, width: u32, height: u32) -> bool {
        self.longest
            .is_some_and(|longest| i64::from(width.max(height)) > i64::from(longest))
    }

    /// Draws on the CPU what `draw` draws inside `bounds`, and lays the result
    /// on the canvas: for a picture with a side longer than the GPU takes,
    /// which it would leave out.
    fn on_cpu(
        &self,
        bounds: Rect,
        map: &Transform,
        draw: impl FnOnce(&Walk<'_>, &Transform) -> Result<(), SceneError>,
    ) -> Result<(), SceneError> {
        let Some(clip) = self.canvas.device_clip_bounds() else {
            return Ok(());
        };
        let clip = Rect {
            x: f64::from(clip.left),
            y: f64::from(clip.top),
            width: f64::from(clip.width()),
            height: f64::from(clip.height()),
        };
        // One pixel more for what rounding and anti-aliasing can add.
        let held = geometry::grown(geometry::mapped(bounds, map), 1.0);
        let Some(shown) = geometry::overlap(held, clip) else {
            return Ok(());
        };
        let region = Region::around(shown)?;
        let info = pixels_info(region.width, region.height);
        let mut surface =
            surfaces::raster(&info, None, None).ok_or(SceneError::Skia("a surface"))?;
        let walk = Walk {
            canvas: surface.canvas(),
            cancel: self.cancel,
            longest: None,
            // What is kept may be the GPU's, which this canvas cannot draw.
            store: None,
        };
        let corner = geometry::moving(-(region.x as f64), -(region.y as f64));
        draw(&walk, &geometry::then(map, &corner))?;
        let drawn = surface.image_snapshot();
        self.canvas.save();
        self.canvas.reset_matrix();
        self.canvas
            .draw_image(drawn, (region.x as f32, region.y as f32), None);
        self.canvas.restore();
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
        let held = held(bounds, map);
        self.canvas.save();
        self.canvas.reset_matrix();
        self.canvas.clip_rect(
            skia_safe::Rect::from_xywh(
                held.x as f32,
                held.y as f32,
                held.width as f32,
                held.height as f32,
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
