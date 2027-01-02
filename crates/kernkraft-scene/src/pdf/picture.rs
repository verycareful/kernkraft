// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Images (ISO 32000-1, 8.9): the document's own pictures, and the pictures
//! made of what PDF has no way to say.

use std::sync::Arc;

use kernkraft_pdf::syntax::ObjectId;

use crate::brush::{adjustment, Kept};
use crate::geometry::{self, Transform};
use crate::painter::Pixels;
use crate::scene::{Adjust, Bitmap, BlendMode, Crop, Layer, LayerId, Step};
use crate::SceneError;

use super::content::Content;
use super::draw::Writer;
use super::reference;

/// The dots an inch of the pictures made here, over the points an inch.
const PIXELS_PER_POINT: f64 = 300.0 / 72.0;

/// A picture of the document's, as cropped and adjusted.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct PictureKey {
    bitmap: usize,
    crop: [u64; 4],
    adjust: [u64; 3],
    grey: bool,
}

/// A picture's pixels with its adjustments made, as the painter makes them.
fn adjusted(rgba: &mut [u8], adjust: Adjust) {
    if adjust == Adjust::default() {
        return;
    }
    let matrix = adjustment(adjust);
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let from: [f32; 4] = std::array::from_fn(|i| f32::from(pixel[i]) / 255.0);
        for (row, value) in matrix.as_chunks::<5>().0.iter().zip(pixel) {
            let mixed: f32 = row.iter().zip(from).map(|(m, v)| m * v).sum::<f32>() + row[4];
            *value = (mixed.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
}

impl Writer<'_> {
    /// An image object of straight RGBA pixels, its see-through parts as a
    /// soft mask.
    pub fn image_object(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        smooth: bool,
    ) -> Result<ObjectId, SceneError> {
        let size = format!("/Width {width} /Height {height} /BitsPerComponent 8");
        let interpolate = if smooth { "/Interpolate true" } else { "" };
        let mask = if rgba.as_chunks::<4>().0.iter().all(|p| p[3] == u8::MAX) {
            String::new()
        } else {
            let alpha = rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
            let id = self.stream(
                &format!(
                    "<< /Type /XObject /Subtype /Image {size} /ColorSpace /DeviceGray {interpolate} >>"
                ),
                alpha,
            )?;
            format!("/SMask {}", reference(id))
        };
        let colour = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        self.stream(
            &format!(
                "<< /Type /XObject /Subtype /Image {size} /ColorSpace /DeviceRGB {interpolate} \
                 {mask} >>"
            ),
            colour,
        )
    }

    pub fn image(
        &mut self,
        out: &mut Content,
        bitmap: &Arc<Bitmap>,
        placement: &Transform,
        crop: Crop,
        adjust: Adjust,
    ) -> Result<(), SceneError> {
        let held = u64::from(bitmap.width) * u64::from(bitmap.height) * 4;
        if bitmap.rgba.len() as u64 != held {
            return Err(SceneError::BadGeometry);
        }
        if held == 0 {
            return Ok(());
        }
        let Some(kept) = Kept::of(bitmap, crop) else {
            return Ok(());
        };
        let key = PictureKey {
            bitmap: Arc::as_ptr(bitmap) as usize,
            crop: [crop.left, crop.top, crop.right, crop.bottom].map(f64::to_bits),
            adjust: [adjust.brightness, adjust.contrast, adjust.transparency].map(f64::to_bits),
            grey: adjust.grey,
        };
        let name = match self.pictures.get(&key) {
            Some(name) => name.clone(),
            None => {
                let mut rgba = kept.rgba;
                adjusted(&mut rgba, adjust);
                let id = self.image_object(&rgba, kept.width, kept.height, true)?;
                let name = self.xobject(id);
                self.pictures.insert(key, name.clone());
                name
            }
        };
        let (shown, local) = (kept.shown, kept.local);
        out.save()?;
        out.transform(placement)?;
        out.op(&[shown.x, shown.y, shown.width, shown.height], "re")?;
        out.op(&[], "W")?;
        out.op(&[], "n")?;
        let width = f64::from(kept.width) * local.xx;
        let height = f64::from(kept.height) * local.yy;
        // An image's first row is at the top of its unit square, which is at
        // 1 where `y` runs downwards.
        out.op(
            &[width, 0.0, 0.0, -height, local.x0, local.y0 + height],
            "cm",
        )?;
        out.named(&name, "Do")?;
        out.restore()
    }

    /// Draws `step` as a picture.
    pub fn whole(
        &mut self,
        out: &mut Content,
        step: &Step,
        place: &Transform,
    ) -> Result<(), SceneError> {
        self.raster(out, step, place, false)
    }

    /// Draws as a picture what the effects of the group `step` cast behind it.
    pub fn cast(
        &mut self,
        out: &mut Content,
        step: &Step,
        place: &Transform,
    ) -> Result<(), SceneError> {
        self.raster(out, step, place, true)
    }

    fn raster(
        &mut self,
        out: &mut Content,
        step: &Step,
        place: &Transform,
        behind: bool,
    ) -> Result<(), SceneError> {
        let mut step = step.clone();
        // The group's own opacity and blend are set where the picture is drawn.
        if let Step::Group { opacity, blend, .. } = &mut step {
            (*opacity, *blend) = (1.0, BlendMode::Normal);
        }
        let area = (place.xx * place.yy - place.xy * place.yx).abs();
        let scale = PIXELS_PER_POINT * area.sqrt();
        if !(scale.is_finite() && scale > 0.0) {
            return Ok(());
        }
        let layer = Layer::new(LayerId(0), vec![step])?;
        let mut pixels = Pixels::default();
        if behind {
            self.painter
                .paint_behind(&layer, scale, &mut pixels, self.progress)?;
        } else {
            self.painter
                .paint(&[layer], scale, None, &mut pixels, self.progress)?;
        }
        if pixels.data.iter().skip(3).step_by(4).all(|&a| a == 0) {
            return Ok(());
        }
        for pixel in pixels.data.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]);
            if alpha > 0 && alpha < 255 {
                for value in &mut pixel[..3] {
                    *value = ((u32::from(*value) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        let id = self.image_object(&pixels.data, pixels.width, pixels.height, true)?;
        let name = self.xobject(id);
        let (x, y) = (pixels.left as f64 / scale, pixels.top as f64 / scale);
        let (width, height) = (
            f64::from(pixels.width) / scale,
            f64::from(pixels.height) / scale,
        );
        out.save()?;
        out.transform(&geometry::then(
            &Transform {
                xx: width,
                yy: -height,
                y0: height,
                ..Transform::default()
            },
            &geometry::moving(x, y),
        ))?;
        out.named(&name, "Do")?;
        out.restore()
    }
}
