// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What laying out text can fail with.

use thiserror::Error;

/// Why text could not be laid out.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TypesetError {
    #[error("the font cannot be shaped with")]
    Unshapeable,
    #[error("the text could not be shaped: {0}")]
    Shaping(String),
    #[error("the embedded font cannot be read: {0}")]
    EmbeddedFont(&'static str),
}
