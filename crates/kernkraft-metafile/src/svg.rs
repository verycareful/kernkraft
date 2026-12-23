// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! SVG pictures, drawn to a bitmap by `kernkraft-thumb`'s checked renderer.
//! Its effects, masks and filters are then what resvg draws, at the detail
//! [`Limits::svg_side`] asks for.

use std::sync::Arc;

use kernkraft_scene::{Bitmap, BlendMode, Crop};

use crate::output::{affine, Clip, Output};
use crate::{Limits, MetafileError, Picture};

/// Points to a CSS pixel (CSS Values and Units 4, 6.2).
const POINTS_PER_PIXEL: f64 = 0.75;

/// Whether the bytes start as XML does.
pub(crate) fn is_markup(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<')
}

pub(crate) fn draw(bytes: &[u8], limits: &Limits) -> Result<Picture, MetafileError> {
    // The side bounds what drawing allocates; the bitmap is then charged
    // against the pixel limit.
    let drawn = kernkraft_thumb::draw_svg_bytes(bytes, limits.svg_side)?;
    let (width, height) = (
        drawn.width * POINTS_PER_PIXEL,
        drawn.height * POINTS_PER_PIXEL,
    );
    let mut out = Output::new(width, height, *limits)?;
    out.take_pixels(u64::from(drawn.image_width) * u64::from(drawn.image_height))?;
    for _ in 0..drawn.refused {
        out.skip("a picture an SVG points to");
    }
    let image = Arc::new(Bitmap {
        width: drawn.image_width,
        height: drawn.image_height,
        rgba: drawn.rgba,
    });
    out.image(
        &Clip::default(),
        image,
        affine(width, 0.0, 0.0, height, 0.0, 0.0),
        Crop::default(),
        1.0,
        BlendMode::Normal,
    )?;
    Ok(out.finish())
}
