// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What fills a shape: one colour, a gradient, a pattern or a tiled picture.
//! Every point a paint names is in layer space.

use std::sync::Arc;

use crate::geometry::{Point, Rect, Transform};
use crate::path::Path;
use crate::scene::Bitmap;

/// A colour in sRGB with straight alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const BLACK: Rgba = Rgba::opaque(0, 0, 0);
    pub const WHITE: Rgba = Rgba::opaque(255, 255, 255);

    pub const fn opaque(r: u8, g: u8, b: u8) -> Rgba {
        Rgba { r, g, b, a: 255 }
    }
}

/// The space colours are mixed in between two stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Space {
    /// The encoded sRGB values.
    #[default]
    Srgb,
    /// Linear light (IEC 61966-2-1).
    Linear,
}

/// The colours of a gradient, each at a share of its length from 0 to 1, in
/// rising order.
#[derive(Debug, Clone, PartialEq)]
pub struct Stops {
    pub list: Vec<(f64, Rgba)>,
    pub space: Space,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Rgba),
    /// Bands square to the line from `from` to `to`.
    Linear {
        from: Point,
        to: Point,
        stops: Stops,
    },
    /// Rings from the ellipse inside `inner` out to the one inside `outer`.
    Radial {
        inner: Rect,
        outer: Rect,
        stops: Stops,
    },
    /// Frames from `inner` out to `outer`.
    Rect {
        inner: Rect,
        outer: Rect,
        stops: Stops,
    },
    /// Copies of `outline` shrinking towards `centre`, where the first stop is.
    PathGradient {
        outline: Path,
        centre: Point,
        stops: Stops,
    },
    /// An 8 by 8 pattern of squares `cell` wide; a set bit, high bit first,
    /// is drawn in the foreground colour.
    Pattern {
        rows: [u8; 8],
        cell: f64,
        foreground: Rgba,
        background: Rgba,
    },
    /// A picture repeated; `placement` takes the unit square to one copy.
    Tile {
        image: Arc<Bitmap>,
        placement: Transform,
        mirror_x: bool,
        mirror_y: bool,
    },
}
