// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The crate's error.

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("a canvas of {width} by {height} pixels is larger than can be drawn")]
    CanvasTooLarge { width: u32, height: u32 },
    #[error("the outline or its depth cannot be made into a solid")]
    BadOutline,
    #[error("a triangle names vertex {index}, and the mesh has {count}")]
    VertexOutOfRange { index: u32, count: usize },
    #[error("this is not a binary glTF file")]
    NotGlb,
    #[error("the model is cut short")]
    Truncated,
    #[error("the model cannot be read: {0}")]
    Model(&'static str),
    #[error("the model's description cannot be read: {0}")]
    Json(String),
    #[error("the model names something outside its own file")]
    OutsideFile,
    #[error("the model names {0} that it does not have")]
    IndexOutOfRange(&'static str),
    #[error("too large to draw: {0} of the model")]
    TooLarge(&'static str),
    #[error("stopped before the model was read")]
    Cancelled,
    #[error("the model needs {0}, which Kern cannot read")]
    Unsupported(String),
    #[error("a picture in the model cannot be read: {0}")]
    Image(String),
}
