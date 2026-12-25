// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Office equations (Office Math Markup Language, ECMA-376 Part 1, 22.1):
//! the model of an equation and its layout with the `MATH` table of an
//! OpenType font.
//!
//! The crate knows nothing of packages or slides. It reads elements of an
//! [`kernkraft_opc::XmlDoc`] somebody else opened, and leaves colours and
//! other looks to the caller, which is told which run properties each glyph
//! and rule takes.

mod chars;
mod error;
mod font;
mod layout;
mod linear;
mod model;
mod omml;
mod write;

pub use error::MathError;
pub use layout::{layout, Chunk, MathBox, MathGlyph, Rule, TextStyle};
pub use linear::{from_linear, normalized, to_linear, LinearError};
pub use model::{
    AccentNode, BorderBoxNode, DelimiterNode, Equation, FractionKind, Justification, MathPara,
    MathRun, NaryNode, Node, PhantomNode, Position, RunStyle, Script, Weight,
};
pub use omml::{is_math, read, MATH_NAMESPACES};
pub use write::write;
