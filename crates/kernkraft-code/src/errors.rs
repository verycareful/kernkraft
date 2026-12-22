// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Syntax errors in code, as the apps receive them. Each app words the message from the kind
//! and the symbol. Only the languages tree-sitter parses here are checked.

/// The most errors one check reports. One mistake can make the grammar misread the rest of a
/// file, and nobody works through a longer list; it also bounds what the app has to draw.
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

/// The syntax errors of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// The errors in order, at most [`MAX_ERRORS`].
    pub errors: Vec<CodeError>,
    /// False when the text was not read to its end, so that no error here does not mean that it
    /// has none: the time for one question ran out, or the text is longer than
    /// [`MAX_CODE_UNITS`](crate::MAX_CODE_UNITS). A check that stops at [`MAX_ERRORS`] is
    /// complete, and so is that of a language that is not checked.
    pub complete: bool,
}

/// One syntax error, in UTF-16 units of the text. A missing symbol has `from == to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeError {
    pub from: usize,
    pub to: usize,
    pub kind: ErrorKind,
    pub symbol: String,
}
