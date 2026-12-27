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
}
