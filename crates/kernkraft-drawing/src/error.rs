// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What can be wrong with a DrawingML element.

/// Why something could not be read or worked out.
#[derive(Debug, thiserror::Error)]
pub enum DrawingError {
    #[error("<{element}> has no {name}")]
    Missing { element: String, name: &'static str },
    #[error("<{element}> has a {name} that cannot be read: {value:?}")]
    BadValue {
        element: String,
        name: &'static str,
        value: String,
    },
    #[error("the colour is the placeholder's, and there is none here")]
    NoPlaceholder,
    #[error("the system colour {0:?} is stored without its last value")]
    UnknownSystemColour(String),
    #[error("the theme has no style {0}")]
    NoStyle(u32),
    #[error("the picture {0:?} is not there")]
    MissingPicture(String),
    #[error("a picture padded for tiling needs more than the pixel limit")]
    PictureTooLarge,
    #[error("the shape has no handle numbered {0}")]
    NoHandle(usize),
    #[error("there is no preset shape {0:?}")]
    UnknownShape(String),
    #[error("the guide {name:?}: {why}")]
    Guide {
        name: String,
        why: crate::geometry::GuideFault,
    },
    #[error("the text cannot be set: {0}")]
    Text(#[from] kernkraft_typeset::TypesetError),
    #[error("a letter's outline cannot be read: {0}")]
    Outline(#[from] kernkraft_font::FontError),
    #[error("a shape's size is not a finite number")]
    BadSize,
    #[error("an equation cannot be set: {0}")]
    Equation(#[from] kernkraft_math::MathError),
}
