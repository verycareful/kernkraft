// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Syntax errors in code, as the apps receive them. Each app words the message from the kind
//! and the symbol. Only the languages tree-sitter parses here are checked.

/// The most errors one check reports.
pub const MAX_ERRORS: usize = 100;

/// What went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The symbol should be here and is not.
    Missing,
    /// The text here does not fit; the symbol is where it starts.
    Unexpected,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::Missing => "missing",
            ErrorKind::Unexpected => "unexpected",
        }
    }
}

/// One syntax error, in UTF-16 units of the text. A missing symbol has `from == to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeError {
    pub from: usize,
    pub to: usize,
    pub kind: ErrorKind,
    pub symbol: String,
}
