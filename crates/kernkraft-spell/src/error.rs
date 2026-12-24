// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

use std::path::PathBuf;

/// Why a dictionary could not be used, or a text not checked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SpellError {
    /// There is no dictionary for the language, given as it was asked for.
    #[error("there is no dictionary for {0}")]
    NoDictionary(String),
    /// A dictionary's file or folder could not be read.
    #[error("{} cannot be read: {reason}", path.display())]
    Unreadable { path: PathBuf, reason: String },
    /// The files are not a Hunspell dictionary.
    #[error("{} is not a usable dictionary: {reason}", path.display())]
    BadDictionary { path: PathBuf, reason: String },
    /// The affix file names an encoding Kern cannot read.
    #[error("{} is written in {name}, which Kern cannot read", path.display())]
    Encoding { path: PathBuf, name: String },
    #[error("{} is larger than a dictionary can be", path.display())]
    TooLarge { path: PathBuf },
    #[error("the check was cancelled")]
    Cancelled,
}

impl SpellError {
    /// The variant's name, which an application branches on.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            SpellError::NoDictionary(_) => "NoDictionary",
            SpellError::Unreadable { .. } => "Unreadable",
            SpellError::BadDictionary { .. } => "BadDictionary",
            SpellError::Encoding { .. } => "Encoding",
            SpellError::TooLarge { .. } => "TooLarge",
            SpellError::Cancelled => "Cancelled",
        }
    }
}
