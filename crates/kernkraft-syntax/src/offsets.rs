// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Positions as parsers give them, made into byte ranges on character
//! boundaries.

use crate::Diagnostic;

/// The byte offset of 1-based `line` and `column`, where the column counts
/// bytes from the start of the line. A column of 0 is the start of the
/// line; a line or column past the end of the text is its end.
pub(crate) fn line_column(text: &str, line: usize, column: usize) -> usize {
    let start = line_start(text, line);
    floor_boundary(text, start.saturating_add(column.saturating_sub(1)))
}

/// The byte offset of 1-based `line` and `column`, where the column counts
/// characters from the start of the line.
pub(crate) fn line_char_column(text: &str, line: usize, column: usize) -> usize {
    let start = line_start(text, line);
    text[start..]
        .char_indices()
        .nth(column.saturating_sub(1))
        .map_or(text.len(), |(at, _)| start + at)
}

/// The byte offset of the `index`-th character (from 0), or the end.
pub(crate) fn char_offset(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(at, _)| at)
}

/// The byte offset where 1-based `line` starts, or the end of the text.
pub(crate) fn line_start(text: &str, line: usize) -> usize {
    let mut start = 0;
    for _ in 1..line.max(1) {
        match text[start..].find('\n') {
            Some(at) => start += at + 1,
            None => return text.len(),
        }
    }
    start
}

/// The greatest character boundary at or before `at`.
pub(crate) fn floor_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// A diagnostic for the bytes `from..to`, on boundaries; an empty range
/// widened to the character at `from`, unless `from` is the end.
pub(crate) fn diagnostic(text: &str, from: usize, to: usize, message: String) -> Diagnostic {
    let from = floor_boundary(text, from);
    let mut to = floor_boundary(text, to.max(from));
    if to == from {
        to = text[from..]
            .chars()
            .next()
            .map_or(from, |c| from + c.len_utf8());
    }
    Diagnostic { from, to, message }
}
