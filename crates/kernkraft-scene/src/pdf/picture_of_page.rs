// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A composed page as a picture file, drawn by the painter as it would draw
//! the screen.

use kernkraft_fs::Progress;
use skia_safe::{images, surfaces, AlphaType, ClipOp, Color, ColorType, Data, EncodedImageFormat};

use crate::geometry::{self, Rect};
use crate::painter::{Painter, Pixels};
use crate::store::Store;
use crate::walk::{pixels_info, Walk};
use crate::{prepare, SceneError};

use super::PdfPage;

/// The file a picture of a page is written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureFormat {
    Png,
    /// With its quality, from 1 to 100.
    Jpeg(u8),
}

/// The most pixels a page's picture may have: 8192 squared, 256 MiB.
const MOST_PIXELS: u64 = 8192 * 8192;

impl Painter {
    /// `page` on white, at `scale` pixels to a point.
    pub fn paint_page(
        &mut self,
        page: &PdfPage,
        scale: f64,
        cancel: &dyn Progress,
    ) -> Result<Pixels, SceneError> {
        let side = |points: f64| (points * scale).round();
        let (width, height) = (side(page.width), side(page.height));
        if !(width >= 1.0 && height >= 1.0) {
            return Err(SceneError::BadGeometry);
        }
        if width * height > MOST_PIXELS as f64 {
            return Err(SceneError::TooLarge);
        }
        let (width, height) = (width as u32, height as u32);
        let row = width as usize * 4;
        let mut data = vec![0; row * height as usize];
        let store = std::cell::RefCell::new(Store::default());
        let mut surface =
            surfaces::wrap_pixels(&pixels_info(width, height), data.as_mut_slice(), row, None)
                .ok_or(SceneError::Skia("a surface"))?;
        let canvas = surface.canvas();
        canvas.clear(Color::WHITE);
        let to_pixels = geometry::scaling(scale);
        for object in &page.objects {
            let nodes = prepare::prepare(&object.steps, self.outlines())?;
            canvas.save();
            if let Some(clip) = object.clip {
                let Rect {
                    x,
                    y,
                    width,
                    height,
                } = geometry::mapped(clip, &to_pixels);
                canvas.clip_rect(
                    skia_safe::Rect::from_xywh(x as f32, y as f32, width as f32, height as f32),
                    ClipOp::Intersect,
                    true,
                );
            }
            let walk = Walk {
                canvas,
                cancel,
                longest: None,
                store: Some(&store),
            };
            walk.nodes(&nodes, &geometry::then(&object.place, &to_pixels))?;
            canvas.restore();
        }
        drop(surface);
        Ok(Pixels {
            left: 0,
            top: 0,
            width,
            height,
            data,
        })
    }
}

/// The bytes of a picture file of `pixels`, which are opaque, as a page on
/// white is.
pub fn encode_picture(pixels: &Pixels, format: PictureFormat) -> Result<Vec<u8>, SceneError> {
    let info = skia_safe::ImageInfo::new(
        (pixels.width as i32, pixels.height as i32),
        ColorType::RGBA8888,
        AlphaType::Opaque,
        None,
    );
    let image = images::raster_from_data(
        &info,
        Data::new_copy(&pixels.data),
        pixels.width as usize * 4,
    )
    .ok_or(SceneError::Skia("a picture"))?;
    let (kind, quality) = match format {
        PictureFormat::Png => (EncodedImageFormat::PNG, None),
        PictureFormat::Jpeg(quality) => (EncodedImageFormat::JPEG, Some(u32::from(quality))),
    };
    image
        .encode(None, kind, quality)
        .map(|data| data.as_bytes().to_vec())
        .ok_or(SceneError::Skia("an encoded picture"))
}
