// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Backslash escapes and character references (CommonMark 0.31.2, sections
//! 2.4 and 2.5).

use std::collections::HashMap;
use std::sync::OnceLock;

/// The named references that end in `;` (the only ones Markdown takes), by
/// name without `&` and `;`.
fn named() -> &'static HashMap<&'static str, &'static str> {
    static NAMED: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    NAMED.get_or_init(|| {
        entities::ENTITIES
            .iter()
            .filter_map(|e| {
                let name = e.entity.strip_prefix('&')?.strip_suffix(';')?;
                Some((name, e.characters))
            })
            .collect()
    })
}

/// A character reference at the start of `s` (which starts with `&`): its
/// length and the text it stands for. A numeric reference to U+0000, a
/// surrogate or a code point past U+10FFFF stands for U+FFFD.
pub(crate) fn reference(s: &str) -> Option<(usize, String)> {
    let b = s.as_bytes();
    if b.first() != Some(&b'&') {
        return None;
    }
    if b.get(1) == Some(&b'#') {
        let (hex, from) = match b.get(2) {
            Some(b'x' | b'X') => (true, 3),
            _ => (false, 2),
        };
        let digits = b[from..]
            .iter()
            .take_while(|c| {
                if hex {
                    c.is_ascii_hexdigit()
                } else {
                    c.is_ascii_digit()
                }
            })
            .count();
        let max = if hex { 6 } else { 7 };
        if digits == 0 || digits > max || b.get(from + digits) != Some(&b';') {
            return None;
        }
        let radix = if hex { 16 } else { 10 };
        let value = u32::from_str_radix(&s[from..from + digits], radix).ok()?;
        let c = match value {
            0 => '\u{FFFD}',
            v => char::from_u32(v).unwrap_or('\u{FFFD}'),
        };
        return Some((from + digits + 1, c.to_string()));
    }
    let len = b[1..]
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric())
        .count();
    if len == 0 || b.get(1 + len) != Some(&b';') {
        return None;
    }
    let text = named().get(&s[1..1 + len])?;
    Some((len + 2, (*text).to_owned()))
}

/// `s` with its backslash escapes and character references resolved, as
/// link destinations, titles and info strings are.
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        match b[i] {
            b'\\' if b.get(i + 1).is_some_and(u8::is_ascii_punctuation) => {
                out.push(char::from(b[i + 1]));
                i += 2;
            }
            b'&' => match reference(&s[i..]) {
                Some((len, text)) => {
                    out.push_str(&text);
                    i += len;
                }
                None => {
                    out.push('&');
                    i += 1;
                }
            },
            _ => {
                let from = i + s[i..].chars().next().map_or(1, char::len_utf8);
                let next = s[from..].find(['\\', '&']).map_or(s.len(), |at| from + at);
                out.push_str(&s[i..next]);
                i = next;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{reference, unescape};

    /// Text that is not ASCII is copied a character at a time.
    #[test]
    fn unescapes_text_that_is_not_ascii() {
        assert_eq!(
            unescape("\u{fffd}\u{e9}\\*&amp;\u{1f600}"),
            "\u{fffd}\u{e9}*&\u{1f600}"
        );
    }

    /// Section 2.5, examples 25 to 31.
    #[test]
    fn references() {
        assert_eq!(reference("&nbsp;"), Some((6, "\u{a0}".to_owned())));
        assert_eq!(reference("&copy;x"), Some((6, "\u{a9}".to_owned())));
        assert_eq!(reference("&#35;"), Some((5, "#".to_owned())));
        assert_eq!(reference("&#X22;"), Some((6, "\"".to_owned())));
        assert_eq!(reference("&#0;"), Some((4, "\u{FFFD}".to_owned())));
        assert_eq!(reference("&#87654321;"), None);
        assert_eq!(reference("&copy"), None);
        assert_eq!(reference("&MadeUpEntity;"), None);
    }

    #[test]
    fn unescapes() {
        assert_eq!(unescape("foo\\+bar&amp;\\q"), "foo+bar&\\q");
    }
}
