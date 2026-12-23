// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What laying out text can fail with.

use std::io::ErrorKind;
use std::path::PathBuf;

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
    #[error("the font file {path} cannot be read: {kind}", path = path.display())]
    FontFile { path: PathBuf, kind: ErrorKind },
    #[error("no font is loaded for this face")]
    NoFont,
    #[error("{0} cannot be laid out")]
    Unsupported(&'static str),
    #[error("{0} is not a usable number")]
    BadMeasure(&'static str),
    #[error("a paragraph has no run to take its size from")]
    EmptyParagraph,
}
