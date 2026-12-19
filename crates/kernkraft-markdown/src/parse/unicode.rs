// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Unicode character classes the CommonMark rules use (section 2.1), and
//! case folding for link labels.

#[path = "unicode_tables.rs"]
mod tables;

/// Unicode punctuation: general category P or S.
pub(crate) fn is_punctuation(c: char) -> bool {
    let code = u32::from(c);
    if code < 0x80 {
        return c.is_ascii_punctuation();
    }
    in_ranges(&tables::PUNCTUATION, code)
}

/// Whether `c` is a letter, mark, number or connector punctuation (general
/// category L, M, N or Pc): the characters a heading's id keeps.
pub(crate) fn is_word(c: char) -> bool {
    let code = u32::from(c);
    if code < 0x80 {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    in_ranges(&tables::WORD, code)
}

fn in_ranges(ranges: &[(u32, u32)], code: u32) -> bool {
    ranges
        .binary_search_by(|&(start, end)| {
            if end < code {
                std::cmp::Ordering::Less
            } else if start > code {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// Unicode whitespace: general category Zs, or tab, line feed, form feed or
/// carriage return.
pub(crate) fn is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\x0c' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// Full Unicode case folding of `s`.
pub(crate) fn fold_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match tables::CASE_FOLDING.binary_search_by_key(&u32::from(c), |&(code, _)| code) {
            Ok(at) => out.push_str(tables::CASE_FOLDING[at].1),
            Err(_) => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{fold_case, is_punctuation, is_whitespace};

    /// Section 2.1: categories P and S, ASCII or not; U+16D6E KIRAT RAI DANDA
    /// is punctuation from Unicode 16.0.0 on.
    #[test]
    fn punctuation() {
        for c in ['!', '~', '\u{a1}', '\u{20ac}', '\u{16d6e}'] {
            assert!(is_punctuation(c), "{c:?}");
        }
        for c in ['a', '1', ' ', '\u{e9}', '\u{5d0}'] {
            assert!(!is_punctuation(c), "{c:?}");
        }
    }

    #[test]
    fn whitespace() {
        assert!(is_whitespace('\u{3000}') && is_whitespace('\t'));
        assert!(!is_whitespace('\u{200b}') && !is_whitespace('a'));
    }

    /// Full folding: a capital sharp S folds to `ss`, as example 540 needs.
    #[test]
    fn folding() {
        assert_eq!(fold_case("\u{1e9e}"), "ss");
        assert_eq!(fold_case("\u{3a3}A"), "\u{3c3}a");
    }
}
