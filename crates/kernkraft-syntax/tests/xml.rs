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

/// Whatever an entity holds, using it over and over is an error at the use that goes past the
/// limit, not a tree of gigabytes: many elements, one long text, or one element of many
/// attributes.
#[test]
fn a_small_file_does_not_expand_into_a_large_one() {
    let attributes: String = (0..500).map(|i| format!("b{i}='' ")).collect();
    for held in [
        "<a/>".repeat(1_000),
        "x".repeat(4_000),
        format!("<a {attributes}/>"),
    ] {
        let uses = 2_000;
        let head = format!("<!DOCTYPE r [<!ENTITY e \"{held}\">]>\n<r>");
        let text = format!("{head}{}</r>", "&e;".repeat(uses));
        let found = check(Format::Xml, &text);
        assert_eq!(found.len(), 1, "{:?}", &held[..8]);
        assert!(found[0].message.contains("expand"), "{:?}", found[0]);
        assert!(found[0].from > head.len() && text[found[0].from..].starts_with("&e;"));
    }
}

/// The same entity through others, declared in any order, after a comment that has a quote and
/// declares it too, small.
#[test]
fn expansion_is_counted_through_other_entities() {
    let dtd = format!(
        "<!-- <!ENTITY a \"-->\n<!ENTITY c \"{}\"><!ENTITY b '{}'><!ENTITY a \"{}\">",
        "&b;".repeat(100),
        "&a;".repeat(100),
        "<x/>".repeat(100)
    );
    let text = format!("<!DOCTYPE r [{dtd}]>\n<r>{}</r>", "&c;".repeat(2));
    let found = check(Format::Xml, &text);
    assert_eq!(found.len(), 1);
    assert!(found[0].message.contains("expand"), "{:?}", found[0]);
}

/// A long document that names a short entity everywhere stays valid.
#[test]
fn many_uses_of_a_short_entity_are_valid() {
    let text = format!(
        "<!DOCTYPE r [<!ENTITY kern \"Kern Desktop\">]>\n<r>{}</r>",
        "<p>&kern; &amp; &#233;</p>\n".repeat(50_000)
    );
    assert_eq!(ranges(&text), []);
}
