// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A page or slide as a list of drawing steps, and the [`Painter`] that turns
//! those steps into premultiplied RGBA pixels with Skia on the CPU. Line,
//! dash, line end, blend and effect names follow DrawingML (ECMA-376 Part 1,
//! 20.1).
//!
//! The crate knows nothing of any file format: whoever builds a [`Layer`]
//! resolves colours, geometry and text first. Lengths are in layer units,
//! `y` down, and angles in degrees clockwise.

mod brush;
mod effects;
mod error;
mod geometry;
mod paint;
mod painter;
mod path;
mod prepare;
mod scene;
mod stroke;

pub use error::SceneError;
pub use geometry::{Point, Rect, Transform};
pub use kernkraft_typeset::fonts::Face;
pub use paint::{Paint, Rgba, Space, Stops};
pub use painter::{Painter, Pixels};
pub use path::{FillRule, Path, Segment};
pub use scene::{Adjust, Bitmap, BlendMode, Crop, Effect, Fade, Glyph, Layer, LayerId, Step};
pub use stroke::{Cap, Compound, Dash, EndKind, EndSize, Join, LineEnd, Stroke};
