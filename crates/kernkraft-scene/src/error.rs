// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What can stop a layer from being measured or painted.

/// Why a layer was not painted.
#[derive(Debug, thiserror::Error)]
pub enum SceneError {
    #[error("painting was cancelled")]
    Cancelled,
    #[error("the picture or an effect needs more than the pixel limit")]
    TooLarge,
    #[error("a coordinate or size is not a finite number")]
    BadGeometry,
    #[error("Skia could not make {0}")]
    Skia(&'static str),
    #[error("a font could not be read")]
    Font(#[from] kernkraft_font::FontError),
    #[error("the PDF could not be written")]
    Pdf(#[from] kernkraft_pdf::PdfError),
}
