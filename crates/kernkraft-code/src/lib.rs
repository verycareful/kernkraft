// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Source files for both Kern apps, in one place: which language a file is,
//! how its text is coloured and which syntax errors it has. Kern Desktop and
//! Kern Android only show what this crate returns.

mod languages;
mod table;

pub use languages::{
    language_by_id, language_for, languages, syntax_format_for, Language, NameRule,
};
