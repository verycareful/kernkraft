// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Source files for both Kern apps, in one place: which language a file is,
//! how its text is coloured and which syntax errors it has. Kern Desktop and
//! Kern Android only show what this crate returns.
//!
//! An app opens a file's text as a [`CodeDocument`], passes on each change, and
//! asks for the colours of a range or for the syntax errors.
//!
//! The tree-sitter grammars make up most of this crate's size. The feature `grammars`, on by
//! default, holds them all. Without it the languages of `TREE_SITTER_LANGUAGES` open as plain
//! text and no code is checked for errors; the others keep their colours.

#[cfg(feature = "grammars")]
mod check;
mod document;
mod documents;
mod errors;
mod highlight;
mod languages;
#[cfg(feature = "grammars")]
mod layers;
mod legacy;
mod lines;
#[cfg(feature = "grammars")]
mod locals;
#[cfg(all(test, feature = "grammars"))]
mod oracle_tests;
mod sublime;
mod table;
#[cfg(feature = "grammars")]
mod tree;

pub use document::{Change, CodeDocument, DocumentError};
pub use documents::CodeDocuments;
pub use errors::{Checked, CodeError, ErrorKind, MAX_ERRORS};
pub use highlight::{Class, Highlights, Span, MAX_CODE_UNITS};
pub use languages::{
    language_by_id, language_for, languages, syntax_format_for, syntax_format_of, Language,
    NameRule,
};
pub use legacy::LEGACY_LANGUAGES;
pub use sublime::SUBLIME_LANGUAGES;
#[cfg(feature = "grammars")]
pub use tree::TREE_SITTER_LANGUAGES;
