// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! TOML as the TOML 1.0 specification defines it.

use kernkraft_syntax::{check, Format};

fn ranges(text: &str) -> Vec<(usize, usize)> {
    check(Format::Toml, text)
        .iter()
        .map(|d| (d.from, d.to))
        .collect()
}

#[test]
fn valid() {
    assert_eq!(
        ranges("title = \"x\"\n[owner]\nname = 'Tom'\ndob = 1979-05-27T07:32:00-08:00\n[[a]]\nb = [1, 2]\n"),
        []
    );
    assert_eq!(ranges(""), []);
}

/// A key defined twice (section "Keys"): the second one is marked.
#[test]
fn duplicate_key() {
    let text = "name = 1\nname = 2\n";
    let found = check(Format::Toml, text);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(&text[found[0].from..found[0].to], "name", "{found:?}");
    assert_eq!(found[0].from, 9);
}

/// A value must be a string, number, boolean, date, array or table.
#[test]
fn unquoted_value() {
    let text = "a = hello\n";
    let found = check(Format::Toml, text);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].from >= 4 && found[0].to <= 9, "{found:?}");
}

#[test]
fn unclosed_table_header() {
    assert_eq!(check(Format::Toml, "[a\nb = 1\n").len(), 1);
}
