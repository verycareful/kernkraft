// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! JSON as RFC 8259 defines it.

use kernkraft_syntax::{check, Format};

fn ranges(text: &str) -> Vec<(usize, usize)> {
    check(Format::Json, text)
        .iter()
        .map(|d| (d.from, d.to))
        .collect()
}

#[test]
fn valid() {
    assert_eq!(ranges("{\"a\": [1, 2.5e3, true, null, \"\\u00e9\"]}\n"), []);
    assert_eq!(ranges("  3  "), []);
}

/// A comma before `}` (section 4 allows none): the error is on the `}`.
#[test]
fn trailing_comma() {
    let found = check(Format::Json, "{\"a\": 1,}");
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].from, found[0].to), (8, 9));
    assert!(!found[0].message.is_empty());
    assert!(!found[0].message.contains("line"), "{}", found[0].message);
}

#[test]
fn missing_comma() {
    // The second member starts where a comma or `}` is expected.
    assert_eq!(ranges("{\"a\": 1\n \"b\": 2}"), [(9, 10)]);
}

/// Empty text is no JSON value: one error, at the end, with nothing to mark.
#[test]
fn empty_text() {
    assert_eq!(ranges(""), [(0, 0)]);
}

#[test]
fn text_after_the_value() {
    assert_eq!(ranges("[1] x"), [(4, 5)]);
}
