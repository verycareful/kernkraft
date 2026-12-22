// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours and syntax errors for code files.
//!
//! [`Kernkraft::code_language`] names the language of a file,
//! [`Kernkraft::code_highlight`] colours a range of its text and
//! [`Kernkraft::code_check`] lists its syntax errors. Positions are UTF-16
//! code units, as JavaScript strings count them. Error messages are left to
//! the app: each error carries its kind and the symbol, and the app words
//! them in its own language.

use kernkraft_code::{CodeError, Language, Span};
use serde::{Deserialize, Serialize};
use tauri::Runtime;

use crate::error::{PluginError, WireError};
use crate::state::Kernkraft;

/// The language of a code file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireCodeLanguage {
    /// The stable id the other code commands take (`rust`, `cpp`).
    pub id: String,
    /// The name people know it by (`Rust`, `C++`).
    pub name: String,
    /// The format `syntax_check` takes for this file (`json`, `toml`,
    /// `yaml` or `xml`), or none when `code_check` is the check to use.
    pub syntax_format: Option<String>,
}

/// A coloured span: UTF-16 code units `start..end` are `class`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSpan {
    pub start: u32,
    pub end: u32,
    /// One of kernkraft-code's fixed classes (`keyword`, `string`, ...).
    pub class: String,
}

/// A syntax error: UTF-16 code units `from..to`, empty where a symbol is missing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireCodeError {
    pub from: u32,
    pub to: u32,
    /// `missing` or `unexpected`.
    pub kind: String,
    /// The missing symbol's name, or the start of the unexpected text.
    pub symbol: String,
}

impl<R: Runtime> Kernkraft<R> {
    /// The language of the file named `path` (a path or a bare name; only
    /// the name is read), falling back to `mime`, or none.
    pub fn code_language(&self, path: String, mime: Option<String>) -> Option<WireCodeLanguage> {
        kernkraft_code::language_for(&path, mime.as_deref()).map(|language| WireCodeLanguage {
            id: language.id.to_owned(),
            name: language.name.to_owned(),
            syntax_format: kernkraft_code::syntax_format_of(language, &path).map(str::to_owned),
        })
    }

    /// The coloured spans of `text` that touch UTF-16 code units
    /// `from..to`, each cut to that range, in order.
    pub fn code_highlight(
        &self,
        language: String,
        text: String,
        from: u32,
        to: u32,
    ) -> Result<Vec<WireSpan>, WireError> {
        let language = known(language)?;
        Ok(
            kernkraft_code::highlight(language.id, &text, from as usize, to as usize)
                .into_iter()
                .map(WireSpan::from)
                .collect(),
        )
    }

    /// The syntax errors of `text`, at most [`kernkraft_code::MAX_ERRORS`],
    /// in order. Empty for a language without a grammar to check against.
    pub fn code_check(
        &self,
        language: String,
        text: String,
    ) -> Result<Vec<WireCodeError>, WireError> {
        let language = known(language)?;
        Ok(kernkraft_code::check(language.id, &text)
            .into_iter()
            .map(WireCodeError::from)
            .collect())
    }
}

/// The language with the id `id`, or an error naming it.
fn known(id: String) -> Result<&'static Language, WireError> {
    kernkraft_code::language_by_id(&id).ok_or_else(|| {
        WireError::from(PluginError::InvalidArgument {
            what: "code language",
            value: id,
        })
    })
}

fn units(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl From<Span> for WireSpan {
    fn from(s: Span) -> WireSpan {
        WireSpan {
            start: units(s.start),
            end: units(s.end),
            class: s.class.as_str().to_owned(),
        }
    }
}

impl From<CodeError> for WireCodeError {
    fn from(e: CodeError) -> WireCodeError {
        WireCodeError {
            from: units(e.from),
            to: units(e.to),
            kind: e.kind.as_str().to_owned(),
            symbol: e.symbol,
        }
    }
}
