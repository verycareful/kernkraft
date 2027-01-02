// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The characters that end lines or are only a place a line may end (the
//! Unicode Line Breaking Algorithm, UAX #14).

/// The characters UAX #14 ends a line at, whatever the width (LB4, LB5).
pub const HARD_BREAKS: [char; 7] = [
    '\n', '\r', '\u{000B}', '\u{000C}', '\u{0085}', '\u{2028}', '\u{2029}',
];

/// The soft hyphen: a break opportunity that shows nothing unless the line
/// breaks there. It is not text here, as in the text search.
pub const SOFT_HYPHEN: char = '\u{00AD}';

/// The characters of `text` that are drawn: neither a hard break, which ends
/// a line, nor a soft hyphen. What the font has to show is this.
pub fn shown(text: &str) -> String {
    text.chars()
        .filter(|&c| c != SOFT_HYPHEN && !HARD_BREAKS.contains(&c))
        .collect()
}

/// `text` with its soft hyphens taken out: the text lines are cut from.
pub fn without_soft_hyphens(text: &str) -> String {
    text.chars().filter(|&c| c != SOFT_HYPHEN).collect()
}
