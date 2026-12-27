// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The drawing steps of a layer.

use std::sync::Arc;

use kernkraft_font::GlyphId;

use crate::error::SceneError;
use crate::geometry::{Point, Rect, Transform};
use crate::paint::{Paint, Rgba};
use crate::path::{FillRule, Path};
use crate::stroke::Stroke;
use crate::{prepare, Face};

/// A decoded picture: straight (not premultiplied) RGBA, rows from the top.
#[derive(Debug, Clone, PartialEq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// How much of a picture is cut off each side, as shares of its size. A
/// negative share leaves room beyond the picture, where nothing is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Crop {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// Changes to a picture's colours, each neutral at zero.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Adjust {
    /// Added to each channel, from -1 to 1.
    pub brightness: f64,
    /// From -1 (flat grey) upwards: channels move away from the middle.
    pub contrast: f64,
    /// From 0 (opaque) to 1 (gone).
    pub transparency: f64,
    /// Whether the picture is drawn in greys.
    pub grey: bool,
}

/// A glyph of a face, with its origin and size in the step's own space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub id: GlyphId,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    /// The point the glyph is turned a quarter anticlockwise about, as
    /// upright characters of a turned line are.
    pub turn_about: Option<Point>,
    /// What the glyph stands for.
    pub text: TextSpan,
}

/// The bytes of a [`Step::Glyphs`] text that one cluster of characters
/// takes. The glyphs of one cluster carry the same span; an empty one says
/// nothing of the glyph, as for a list's bullet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextSpan {
    pub start: u32,
    pub end: u32,
}

/// How a group's colours meet those under it (ECMA-376 Part 1, 20.1.10.11,
/// with plain painting over as `Normal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Darken,
    Lighten,
    Overlay,
}

/// The opacity of a reflection along the line from `from` to `to`:
/// `start_alpha` up to the share `start` of the line, `end_alpha` from the
/// share `end`, and in proportion between.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade {
    pub from: Point,
    pub to: Point,
    pub start_alpha: f64,
    pub start: f64,
    pub end_alpha: f64,
    pub end: f64,
}

/// A soft effect on a group (ECMA-376 Part 1, 20.1.8). A radius is how far
/// the blur reaches from the edge it softens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// The group behind itself in one colour, mapped by `transform` and then
    /// moved `distance` towards `direction`.
    OuterShadow {
        blur: f64,
        distance: f64,
        direction: f64,
        colour: Rgba,
        transform: Transform,
    },
    /// Shade inside the group's edge, from the side opposite `direction`.
    InnerShadow {
        blur: f64,
        distance: f64,
        direction: f64,
        colour: Rgba,
    },
    Glow {
        radius: f64,
        colour: Rgba,
    },
    SoftEdge {
        radius: f64,
    },
    /// The group's mirror image: `transform` mirrors it, then it is moved
    /// `distance` towards `direction` and faded.
    Reflection {
        blur: f64,
        distance: f64,
        direction: f64,
        transform: Transform,
        fade: Fade,
    },
    Blur {
        radius: f64,
    },
}

/// One thing to draw. Later steps draw over earlier ones.
#[derive(Clone)]
pub enum Step {
    Fill {
        path: Path,
        paint: Paint,
        rule: FillRule,
    },
    Stroke {
        path: Path,
        paint: Paint,
        stroke: Stroke,
    },
    Glyphs {
        face: Arc<Face>,
        glyphs: Vec<Glyph>,
        /// The text the glyphs' spans point into, so that it can be found
        /// again where the drawing is written out; empty where not known.
        text: Arc<str>,
        paint: Paint,
        /// From the glyphs' space to the layer's.
        transform: Transform,
    },
    Image {
        image: Arc<Bitmap>,
        /// From the unit square to the picture's place in the layer.
        placement: Transform,
        crop: Crop,
        adjust: Adjust,
    },
    Group {
        steps: Vec<Step>,
        opacity: f64,
        blend: BlendMode,
        clip: Option<Path>,
        effects: Vec<Effect>,
    },
}

/// A layer's number in its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LayerId(pub u64);

/// The steps of one object, painted as one picture.
#[derive(Clone)]
pub struct Layer {
    pub id: LayerId,
    /// Everything the steps paint, effects included.
    pub bounds: Rect,
    pub steps: Vec<Step>,
}

impl Layer {
    /// A layer whose bounds are measured from its steps.
    pub fn new(id: LayerId, steps: Vec<Step>) -> Result<Layer, SceneError> {
        let bounds = prepare::bounds(&steps)?;
        Ok(Layer { id, bounds, steps })
    }
}
