// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text layout for every format kernkraft draws: the choice of fonts, the
//! shaping of runs (OpenType 1.9, `GSUB` and `GPOS`), where lines may end
//! (UAX #14) and the order bidirectional text is shown in (UAX #9).
//!
//! The crate knows nothing of any file format.

mod bidi;
mod breaking;
pub mod bullet;
pub mod caret;
pub mod cjk;
pub mod eot;
mod error;
pub mod fit;
pub mod fonts;
pub mod frame;
mod graphemes;
mod items;
pub mod line;
pub mod line_break;
pub mod mirror;
mod mirrored_table;
pub mod number;
pub mod paragraph;
pub mod script;
mod setting;
pub mod shape;
pub mod tabs;

pub use error::TypesetError;
