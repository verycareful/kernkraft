// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! DrawingML (ECMA-376 Part 1, clause 20.1): themes, colours, fills, lines
//! and shape geometry, turned into drawing steps.
//!
//! The crate reads elements from an [`kernkraft_opc::XmlDoc`] somebody else
//! opened: it knows nothing of packages or of slides.

mod colour;
mod error;
mod fill;
mod frame;
mod geometry;
mod line;
mod pattern_table;
mod preset_colours;
mod style;
mod theme;
mod xml;

pub use colour::{Change, Colour, LinearRgba, Palette};
pub use error::DrawingError;
pub use fill::{
    fill_step, paint, Course, Fill, Gradient, GradientStop, Insets, PatternFill, PictureFill,
    PictureMode,
};
pub use frame::{Frame, Picture, Surroundings};
pub use geometry::{
    outline, preset_names, shape_steps, Adjustments, Axis, Connection, CustomGeometry, Geometry,
    GuideFault, Handle, Outline, OutlinePath, PathFill, Size,
};
pub use line::{line_step, EndStyle, Line};
pub use style::{ShapeStyle, StyleRef, ThemeFont};
pub use theme::{ColourMap, ColourScheme, FontCollection, FontScheme, FormatScheme, Slot, Theme};
