// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a texture: smaller copies for small faces, and a blend of the four
//! nearest texels.

use std::sync::Arc;

use crate::model::{Bitmap, Texture, Wrap};

/// The sRGB transfer function undone (IEC 61966-2-1).
pub(crate) fn to_linear(v: f64) -> f64 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// A texture with each level half the size of the one before.
pub(crate) struct Mipmapped {
    texture: Texture,
    /// Shared by every texture over the same picture.
    smaller: Arc<Vec<Bitmap>>,
}

fn halved(from: &Bitmap) -> Bitmap {
    let width = (from.width / 2).max(1);
    let height = (from.height / 2).max(1);
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0_u16; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let texel = from.texel(
                    (x * 2 + dx).min(from.width - 1),
                    (y * 2 + dy).min(from.height - 1),
                );
                for (total, v) in sum.iter_mut().zip(texel) {
                    *total += u16::from(v);
                }
            }
            rgba.extend(sum.map(|v| ((v + 2) / 4) as u8));
        }
    }
    Bitmap {
        width,
        height,
        rgba,
    }
}

impl Bitmap {
    fn texel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = (y as usize * self.width as usize + x as usize) * 4;
        self.rgba
            .get(at..at + 4)
            .and_then(|v| v.try_into().ok())
            .unwrap_or_default()
    }
}

fn wrapped(at: i64, size: u32, mode: Wrap) -> u32 {
    let size = i64::from(size.max(1));
    let inside = match mode {
        Wrap::Repeat => at.rem_euclid(size),
        Wrap::Clamp => at.clamp(0, size - 1),
        Wrap::Mirror => {
            let turn = at.rem_euclid(2 * size);
            turn.min(2 * size - 1 - turn)
        }
    };
    inside as u32
}

impl Mipmapped {
    pub fn new(texture: Texture) -> Self {
        let mut smaller: Vec<Bitmap> = Vec::new();
        loop {
            let last = smaller.last().unwrap_or(&texture.image);
            if last.width <= 1 && last.height <= 1 {
                break;
            }
            let next = halved(last);
            smaller.push(next);
        }
        Self {
            texture,
            smaller: Arc::new(smaller),
        }
    }

    /// `texture` with the levels of `like`, which shows the same picture.
    pub fn like(texture: Texture, like: &Mipmapped) -> Self {
        Self {
            texture,
            smaller: Arc::clone(&like.smaller),
        }
    }

    /// The colour at `uv` as shares of 1, where a pixel covers about
    /// `2^detail` texels of the full size each way. (0, 0) is the top left.
    pub fn read(&self, uv: [f64; 2], detail: f64) -> [f64; 4] {
        let size = f64::from(self.texture.image.width.max(self.texture.image.height));
        // `detail` is in texture coordinates a pixel; the size turns it into
        // texels.
        let level = (detail + size.log2()).round().max(0.0) as usize;
        let image = match level.min(self.smaller.len()) {
            0 => &self.texture.image,
            n => &self.smaller[n - 1],
        };
        let [wrap_u, wrap_v] = self.texture.wrap;
        let x = uv[0] * f64::from(image.width);
        let y = uv[1] * f64::from(image.height);
        let texel = |x: i64, y: i64| {
            image.texel(
                wrapped(x, image.width, wrap_u),
                wrapped(y, image.height, wrap_v),
            )
        };
        if self.texture.nearest {
            return texel(x.floor() as i64, y.floor() as i64).map(|v| f64::from(v) / 255.0);
        }
        // Texel centres lie half a texel in.
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = (x - left, y - top);
        let (left, top) = (left as i64, top as i64);
        let corners = [
            (texel(left, top), (1.0 - fx) * (1.0 - fy)),
            (texel(left + 1, top), fx * (1.0 - fy)),
            (texel(left, top + 1), (1.0 - fx) * fy),
            (texel(left + 1, top + 1), fx * fy),
        ];
        std::array::from_fn(|i| {
            corners
                .iter()
                .map(|(t, share)| f64::from(t[i]) * share)
                .sum::<f64>()
                / 255.0
        })
    }
}
