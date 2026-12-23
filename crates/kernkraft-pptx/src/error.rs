// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What can go wrong with a deck.

use kernkraft_drawing::DrawingError;
use kernkraft_opc::OpcError;
use kernkraft_scene::SceneError;

#[derive(Debug, thiserror::Error)]
pub enum PptxError {
    #[error(transparent)]
    Package(#[from] OpcError),
    #[error("the file is a package but not a presentation")]
    NotAPresentation,
    #[error("{part}: {why}")]
    Malformed { part: String, why: String },
    #[error("there is no slide {0}")]
    NoSlide(u32),
    #[error(transparent)]
    Drawing(#[from] DrawingError),
    #[error(transparent)]
    Scene(#[from] SceneError),
    #[error("opening was cancelled")]
    Cancelled,
}
