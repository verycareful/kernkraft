// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! DrawingML (ECMA-376 Part 1, clauses 20.1 and 21.1): themes, colours,
//! fills, lines, shape geometry and text, turned into drawing steps.
//!
//! The crate reads elements from an [`kernkraft_opc::XmlDoc`] somebody else
//! opened: it knows nothing of packages or of slides.

mod colour;
mod effect;
mod error;
mod fill;
mod frame;
mod geometry;
mod group;
mod line;
mod mc;
mod pattern_table;
mod picture;
mod preset_colours;
mod style;
mod table;
mod text;
mod theme;
mod xml;

pub use colour::{hsl_shifted, Change, Colour, LinearRgba, Palette};
pub use effect::{read_effects, shape_effects, with_effects, EffectSpec, Reshape};
pub use error::DrawingError;
pub use fill::{
    fill_step, paint, Course, Fill, Gradient, GradientStop, Insets, PatternFill, PictureFill,
    PictureMode,
};
pub use frame::{Frame, Picture, Surroundings};
pub use geometry::{
    adjustment_values, drag_handle, outline, preset_names, shape_steps, warp_names, Adjustments,
    Axis, Connection, CustomGeometry, Geometry, GuideFault, Handle, Outline, OutlinePath, PathFill,
    Size,
};
pub use group::{carry, composed, turn_of, turned, GroupTransform};
pub use line::{line_step, EndStyle, Line};
pub use mc::alternate_children;
pub use picture::{picture_steps, PictureEffects, Recolour};
pub use style::{ShapeStyle, StyleRef, ThemeFont};
pub use table::{table_steps, table_style, CellText, DrawnTable, TableSource};
pub use text::{
    read_text, set_text, text_steps, text_steps_of, BodyProperties, BulletLook, Inherited, Link,
    Look, Strike, StyleText, Text, TextContext, TextPlace, TextSource, Underline, UnderlinePattern,
    UNDERLINES,
};
pub use theme::{ColourMap, ColourScheme, FontCollection, FontScheme, FormatScheme, Slot, Theme};
