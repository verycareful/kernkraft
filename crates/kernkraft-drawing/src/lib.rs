// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! DrawingML (ECMA-376 Part 1, clause 20.1): themes and colours, turned into
//! the values the drawing steps take.
//!
//! The crate reads elements from an [`kernkraft_opc::XmlDoc`] somebody else
//! opened: it knows nothing of packages or of slides.

mod colour;
mod error;
mod preset_colours;
mod theme;
mod xml;

pub use colour::{Change, Colour, LinearRgba, Palette};
pub use error::DrawingError;
pub use theme::{ColourMap, ColourScheme, FontCollection, FontScheme, Slot, Theme};
