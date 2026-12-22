// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! YAML as the YAML 1.2.2 specification defines it.

use kernkraft_syntax::{check, Format};

fn count(text: &str) -> usize {
    check(Format::Yaml, text).len()
}

#[test]
fn valid() {
    assert_eq!(count("a: 1\nb:\n  - x\n  - {c: d}\n"), 0);
    assert_eq!(count(""), 0);
}

/// A stream of documents separated by `---` is valid (section 9.2).
#[test]
fn multi_document_streams_are_valid() {
    assert_eq!(count("---\na: 1\n---\nb: 2\n...\n---\n- c\n"), 0);
}

/// A key indented under a scalar value.
#[test]
fn bad_indentation() {
    let text = "a: 1\n b: 2\n";
    let found = check(Format::Yaml, text);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].from >= 5,
        "the error is on the second line: {found:?}"
    );
    assert!(!found[0].message.is_empty());
}

/// A flow sequence with no `]`.
#[test]
fn unclosed_flow_sequence() {
    let found = check(Format::Yaml, "a: [1, 2\nb: 3\n");
    assert_eq!(found.len(), 1, "{found:?}");
}

/// A directive with no document after it is an error, found at once.
#[test]
fn directive_alone() {
    for text in ["%", "%a", "%YAML", "%TAG", "%66=s"] {
        assert_eq!(count(text), 1, "{text:?}");
    }
}

/// Aliases that name aliases are valid, and the check reads them without
/// expanding them: 24 lines here would double to 16 million nodes in a
/// tree, and a few hundred kilobytes of copies of one scalar to 900 MB.
#[test]
fn aliases_are_never_expanded() {
    let mut fan_out = String::from("a0: &a0 [x]\n");
    for i in 1..40 {
        fan_out.push_str(&format!(
            "a{i}: &a{i} {{? [*a{p}, *a{p}] : 1}}\n",
            p = i - 1
        ));
    }
    let mut copies = format!("s: &s \"{}\"\nl: [", "y".repeat(10_000));
    copies.push_str(&"*s, ".repeat(90_000));
    copies.push_str("*s]\n");
    for text in [fan_out, copies] {
        let started = std::time::Instant::now();
        assert_eq!(count(&text), 0);
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
    }
    assert_eq!(count("a: *missing\n"), 1);
}
