// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Malformed input never panics, and every range is on character
//! boundaries: 2 000 random strings for each format.

use kernkraft_syntax::{check, Format};

#[test]
fn never_panics() {
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    // Each format's punctuation is over-weighted, with characters of every
    // width.
    let alphabet: Vec<char> =
        "{}[]\":,0123456789.eE-+ \n\ttrue nullfalse=#'<>/?!&;-|*&%@`\\x\u{e9}\u{1f604}\u{0}"
            .chars()
            .collect();
    for format in [Format::Json, Format::Toml, Format::Yaml, Format::Xml] {
        for _ in 0..2_000 {
            let len = (next() % 120) as usize;
            let text: String = (0..len)
                .map(|_| alphabet[(next() >> 8) as usize % alphabet.len()])
                .collect();
            for d in check(format, &text) {
                assert!(
                    d.from <= d.to && d.to <= text.len(),
                    "{format:?} {text:?} {d:?}"
                );
                assert!(text.is_char_boundary(d.from) && text.is_char_boundary(d.to));
            }
        }
    }
}
