// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Every range is in UTF-8 bytes on character boundaries, at the offending
//! token, whatever characters come before it.

use kernkraft_syntax::{check, Format};

/// The text before each error holds characters of two and four bytes.
#[test]
fn errors_after_wide_characters() {
    let cases = [
        // The error is the `}` after the comma.
        (Format::Json, "{\"\u{1f604}\u{e9}\": 1,}", "}"),
        (
            Format::Toml,
            "\"\u{1f604}\u{e9}\" = 1\n\"\u{1f604}\u{e9}\" = 2\n",
            "\"\u{1f604}\u{e9}\"",
        ),
        (Format::Xml, "<a>\u{1f604}\u{e9}</b>", "<"),
        (Format::Yaml, "\u{1f604}\u{e9}: [1\n", ""),
    ];
    for (format, text, token) in cases {
        let found = check(format, text);
        assert_eq!(found.len(), 1, "{format:?} {found:?}");
        let d = &found[0];
        assert!(d.from <= d.to && d.to <= text.len(), "{format:?} {d:?}");
        assert!(
            text.is_char_boundary(d.from) && text.is_char_boundary(d.to),
            "{format:?} {d:?}"
        );
        if !token.is_empty() {
            assert!(
                text[d.from..].starts_with(token),
                "{format:?} {d:?} in {text:?}"
            );
        }
    }
}

/// The JSON error after a two-byte and a four-byte character is on the byte
/// of the token, not the character count.
#[test]
fn json_offset_is_in_bytes() {
    let text = "[\"\u{1f604}\u{e9}\" 1]";
    let found = check(Format::Json, text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].from, text.find('1').unwrap_or(0));
}
