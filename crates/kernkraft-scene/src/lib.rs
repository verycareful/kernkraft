// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A page or slide as a list of drawing steps, and the [`Painter`] that turns
//! those steps into premultiplied RGBA pixels with Skia: on the GPU where
//! there is one, on the CPU where there is not, saying why. Line, dash, line
//! end, blend and effect names follow DrawingML (ECMA-376 Part 1, 20.1).
//!
//! The crate knows nothing of any file format: whoever builds a [`Layer`]
//! resolves colours, geometry and text first. Lengths are in layer units,
//! `y` down, and angles in degrees clockwise.

mod backend;
mod boolean;
mod brush;
mod crash;
mod effects;
mod error;
mod geometry;
mod glyphs;
mod gpu;
mod key;
mod paint;
mod painter;
mod path;
mod pdf;
mod prepare;
mod reuse;
mod scene;
mod store;
mod stroke;
mod walk;

pub use backend::{Api, Backend, CpuReason, PainterOptions};
pub use boolean::{combine, extent, pieces, PathOp};
pub use error::SceneError;
pub use geometry::{Point, Rect, Transform};
pub use kernkraft_typeset::fonts::Face;
pub use paint::{Paint, Rgba, Space, Stops};
pub use painter::{Painter, Pixels};
pub use path::{FillRule, Path, Segment};
pub use pdf::{
    encode_picture, write_pdf, PdfDocument, PdfLink, PdfObject, PdfPage, PdfTag, PdfTarget,
    PictureFormat,
};
pub use scene::{
    Adjust, Bitmap, BlendMode, Crop, Effect, Fade, Glyph, Layer, LayerId, Step, TextSpan,
};
pub use stroke::{Cap, Compound, Dash, EndKind, EndSize, Join, LineEnd, Stroke};
