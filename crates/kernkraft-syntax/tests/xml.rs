// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! XML as the XML 1.0 specification defines it.

use kernkraft_syntax::{check, Format};

fn ranges(text: &str) -> Vec<(usize, usize)> {
    check(Format::Xml, text)
        .iter()
        .map(|d| (d.from, d.to))
        .collect()
}

#[test]
fn valid() {
    assert_eq!(
        ranges("<?xml version=\"1.0\"?>\n<a x='1'><b/>text<!-- c --></a>\n"),
        []
    );
    // A document type declaration with an internal entity.
    assert_eq!(ranges("<!DOCTYPE a [<!ENTITY e \"v\">]>\n<a>&e;</a>"), []);
}

#[test]
fn unclosed_element() {
    assert_eq!(check(Format::Xml, "<a><b></a>").len(), 1);
    assert_eq!(check(Format::Xml, "<a>").len(), 1);
}

/// An end tag must name the element it ends: the error is on that tag.
#[test]
fn mismatched_end_tag() {
    let text = "<a>\n<b></c>\n</a>";
    let found = check(Format::Xml, text);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].from, 7, "{found:?}");
}

/// A document has one root element.
#[test]
fn two_roots() {
    assert_eq!(check(Format::Xml, "<a/><b/>").len(), 1);
}

/// An external entity names a file; it is never read. The check answers
/// with or without an error, and no error is about reading the file.
#[test]
fn a_dtd_is_not_fetched() {
    let text = "<!DOCTYPE a SYSTEM \"/nonexistent/kernkraft-test.dtd\" [<!ENTITY x SYSTEM \"/nonexistent/x.xml\">]>\n<a>&x;</a>";
    for found in check(Format::Xml, text) {
        assert!(
            !found.message.to_lowercase().contains("no such file"),
            "{found:?}"
        );
    }
    let text = "<!DOCTYPE a SYSTEM \"/nonexistent/kernkraft-test.dtd\">\n<a/>";
    assert_eq!(ranges(text), []);
}

/// Entities that expand without end are an error, not a hang.
#[test]
fn entity_expansion_is_bounded() {
    let mut dtd = String::from("<!ENTITY e0 \"lol\">");
    for i in 1..10 {
        let prev = format!("&e{};", i - 1);
        dtd.push_str(&format!("<!ENTITY e{i} \"{}\">", prev.repeat(10)));
    }
    let text = format!("<!DOCTYPE a [{dtd}]>\n<a>&e9;</a>");
    assert_eq!(check(Format::Xml, &text).len(), 1);
}

/// Elements nested deeper than the limit are an error at the first tag past
/// it, found before the tree is built, so the stack never runs out.
#[test]
fn deep_nesting_is_an_error_not_a_crash() {
    let deep = "<a>".repeat(20_000);
    // An empty range is widened to the character there, as for every error.
    assert_eq!(ranges(&deep), [(3 * 256, 3 * 256 + 1)]);
    let message = &check(Format::Xml, &deep)[0].message;
    assert!(message.contains("nested more than 256"), "{message}");
    let fits = format!("{}{}", "<a>".repeat(256), "</a>".repeat(256));
    assert!(ranges(&fits).is_empty());
}

/// Comments, CDATA, processing instructions, a document type with an
/// internal subset, empty elements and quoted `>` add no depth.
#[test]
fn only_open_elements_count_toward_depth() {
    let inner = "<!-- <a> --><![CDATA[<a>]]><?pi <a>?><e/><f x=\"a>b\"></f>";
    let text = format!(
        "<!DOCTYPE r [<!ENTITY e \"<a>\">]><r>{}</r>",
        inner.repeat(5_000)
    );
    assert!(ranges(&text).is_empty(), "{:?}", ranges(&text));
}
