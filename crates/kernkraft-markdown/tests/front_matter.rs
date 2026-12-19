// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Front matter: a YAML mapping between `---` lines at the top of the file
//! becomes a table before the body, keys across the header and their values
//! in one row, as GitHub and Kern Android show it. Front matter that is not a
//! mapping is shown as written, in a code block, and reported.

mod common;

use common::{attr, opening_tags, rendered, without_sourcepos};
use kernkraft_markdown::ProblemKind;

/// The cells of the first table in `html`: header cells, then body cells.
fn cells(html: &str) -> (Vec<String>, Vec<String>) {
    let grab = |tag: &str| {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let mut out = Vec::new();
        let mut rest = html;
        while let Some(at) = rest.find(&open) {
            let after = &rest[at + open.len()..];
            let end = after.find(&close).unwrap_or(after.len());
            out.push(after[..end].to_owned());
            rest = &after[end..];
        }
        out
    };
    (grab("th"), grab("td"))
}

#[test]
fn front_matter_table() {
    let out = rendered("---\ntitle: T\n---\n# H\n");
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    let table = out.body.find("<table").unwrap_or(usize::MAX);
    let heading = out.body.find("<h1").unwrap_or(usize::MAX);
    assert!(table < heading && heading < out.body.len(), "{}", out.body);
    let tables = opening_tags(&out.body, "table");
    assert_eq!(
        attr(tables[0], "class"),
        Some("front-matter"),
        "{}",
        out.body
    );
    assert_eq!(
        attr(tables[0], "data-sourcepos"),
        Some("1:1-3:3"),
        "{}",
        out.body
    );
    let (head, body) = cells(&out.body);
    assert_eq!(head, ["title"]);
    assert_eq!(body, ["T"]);
    assert_eq!(
        opening_tags(&out.body, "tr").len(),
        2,
        "one header row, one body row"
    );
}

/// Kern Android's case: keys in source order, and the body after the table.
#[test]
fn front_matter_keys_in_order() {
    let out = rendered("---\ntitle: Hello\ntags: [a, b]\n---\n\nBody\n");
    let plain = without_sourcepos(&out.body);
    assert!(
        plain.starts_with("<table class=\"front-matter\">"),
        "{plain}"
    );
    let (head, body) = cells(&plain);
    assert_eq!(head, ["title", "tags"]);
    assert_eq!(body[0], "Hello");
    assert!(plain.contains("<p>Body</p>"), "{plain}");
}

/// A value that is itself a list or a mapping is shown as its YAML text.
#[test]
fn front_matter_nested_values_are_yaml() {
    let out = rendered("---\ntags: [a, b]\nauthor:\n  name: N\n---\n");
    let (_, body) = cells(&out.body);
    assert_eq!(body.len(), 2, "{}", out.body);
    assert!(
        body[0].contains("- a") && body[0].contains("- b"),
        "{}",
        body[0]
    );
    assert!(body[1].contains("name: N"), "{}", body[1]);
}

/// Scalars are their text: numbers and booleans as written in YAML 1.2's core
/// schema, null as an empty cell.
#[test]
fn front_matter_scalars() {
    let out = rendered("---\nn: 3\nb: true\nz: ~\n---\n");
    let (head, body) = cells(&out.body);
    assert_eq!(head, ["n", "b", "z"]);
    assert_eq!(body, ["3", "true", ""]);
}

/// Values are text, never markup.
#[test]
fn front_matter_is_escaped() {
    let out = rendered("---\nt: <b onclick=\"x()\">x</b>\n---\n");
    assert!(!out.body.contains("<b onclick"), "{}", out.body);
    assert!(out.body.contains("&lt;b onclick="), "{}", out.body);
}

/// Front matter that is not valid YAML: shown as written in a code block, and
/// one problem on the lines from the opening to the closing `---`.
#[test]
fn front_matter_invalid() {
    let out = rendered("---\na: [1\n---\n");
    assert!(opening_tags(&out.body, "table").is_empty(), "{}", out.body);
    assert_eq!(opening_tags(&out.body, "pre").len(), 1, "{}", out.body);
    assert!(out.body.contains("a: [1"), "{}", out.body);
    assert_eq!(out.problems.len(), 1, "{:?}", out.problems);
    assert_eq!(out.problems[0].kind, ProblemKind::FrontMatter);
    assert_eq!(out.problems[0].lines, (1, 3));
    assert!(!out.problems[0].message.is_empty());
}

/// A directive with no document after it is invalid YAML, reported, never
/// read for ever.
#[test]
fn front_matter_directive_alone() {
    let out = rendered("---\n%TAG\n---\nText\n");
    assert_eq!(out.problems.len(), 1, "{:?}", out.problems);
    assert_eq!(out.problems[0].kind, ProblemKind::FrontMatter);
}

/// Valid YAML that is not a mapping (here a list) has no keys for a table:
/// shown as written and reported, like invalid YAML.
#[test]
fn front_matter_not_a_mapping() {
    let out = rendered("---\n- a\n- b\n---\nText\n");
    assert!(opening_tags(&out.body, "table").is_empty(), "{}", out.body);
    assert_eq!(out.problems.len(), 1, "{:?}", out.problems);
    assert_eq!(out.problems[0].kind, ProblemKind::FrontMatter);
    assert_eq!(out.problems[0].lines, (1, 4));
    assert!(
        without_sourcepos(&out.body).contains("<p>Text</p>"),
        "{}",
        out.body
    );
}

/// Empty front matter shows nothing and is no problem.
#[test]
fn front_matter_empty() {
    let out = rendered("---\n---\nText\n");
    assert!(opening_tags(&out.body, "table").is_empty(), "{}", out.body);
    assert!(opening_tags(&out.body, "pre").is_empty(), "{}", out.body);
    assert!(out.problems.is_empty(), "{:?}", out.problems);
}
