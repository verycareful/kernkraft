// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Source files for both Kern apps, in one place: which language a file is,
//! how its text is coloured and which syntax errors it has. Kern Desktop and
//! Kern Android only show what this crate returns.

mod check;
mod highlight;
mod languages;
mod legacy;
mod sublime;
mod table;
mod tree;

pub use check::{check, CodeError, ErrorKind, MAX_ERRORS};
pub use highlight::{highlight, Class, Span, MAX_CODE_UNITS};
pub use languages::{
    language_by_id, language_for, languages, syntax_format_for, syntax_format_of, Language,
    NameRule,
};
pub use legacy::LEGACY_LANGUAGES;
pub use sublime::SUBLIME_LANGUAGES;
pub use tree::TREE_SITTER_LANGUAGES;
