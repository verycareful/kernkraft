// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What can go wrong with a book.

use kernkraft_opc::OpcError;

#[derive(Debug, thiserror::Error)]
pub enum EpubError {
    #[error(transparent)]
    Archive(#[from] OpcError),
    #[error("not an EPUB book: {0}")]
    NotABook(&'static str),
    /// The book is protected; the name is the scheme's, where it shows.
    #[error("the book is protected by DRM ({0}) and cannot be opened")]
    Drm(&'static str),
    #[error("{entry}: {why}")]
    Malformed { entry: String, why: String },
    #[error("there is no chapter {0}")]
    NoChapter(String),
    #[error("the chapter has no block {0} that holds text")]
    NoBlock(usize),
    #[error("there is no picture {0}")]
    NoImage(String),
    #[error("{entry} is not saved: its encoding would not keep its bytes")]
    Encoding { entry: String },
    #[error("{entry} is not saved: the edit has no safe place in its markup")]
    NoPlace { entry: String },
    #[error("{0} is not something this book can hold")]
    BadValue(String),
    #[error("{0}")]
    Refused(&'static str),
    #[error("cancelled")]
    Cancelled,
}
