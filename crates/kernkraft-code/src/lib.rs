// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Source files for both Kern apps, in one place: which language a file is,
//! how its text is coloured and which syntax errors it has. Kern Desktop and
//! Kern Android only show what this crate returns.
//!
//! An app opens a file's text as a [`CodeDocument`], passes on each change, and
//! asks for the colours of a range or for the syntax errors.

mod check;
mod document;
mod documents;
mod highlight;
mod languages;
mod layers;
mod legacy;
mod lines;
mod locals;
#[cfg(test)]
mod oracle_tests;
mod sublime;
mod table;
mod tree;

pub use check::{CodeError, ErrorKind, MAX_ERRORS};
pub use document::{Change, CodeDocument, DocumentError};
pub use documents::CodeDocuments;
pub use highlight::{Class, Span, MAX_CODE_UNITS};
pub use languages::{
    language_by_id, language_for, languages, syntax_format_for, syntax_format_of, Language,
    NameRule,
};
pub use legacy::LEGACY_LANGUAGES;
pub use sublime::SUBLIME_LANGUAGES;
pub use tree::TREE_SITTER_LANGUAGES;
