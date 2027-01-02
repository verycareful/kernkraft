// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The lossless XML tree: what nobody edited is written as it was, an edit
//! changes its own bytes, and namespaces stay declared.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kernkraft_opc::{Limits, Name, NodeId, OpcError, XmlDoc};

const A: &str = "http://example.org/a";
const B: &str = "http://example.org/b";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

fn parse(text: &str) -> XmlDoc {
    parse_bytes(text.as_bytes()).unwrap()
}

fn parse_bytes(bytes: &[u8]) -> Result<XmlDoc, OpcError> {
    XmlDoc::parse(Arc::from(bytes), &Limits::default())
}

fn written(doc: &XmlDoc) -> String {
    String::from_utf8(doc.to_bytes()).unwrap()
}

fn child(doc: &XmlDoc, node: NodeId, at: usize) -> NodeId {
    doc.children(node).nth(at).unwrap()
}

fn name<'a>(namespace: &'a str, prefix: &'a str, local: &'a str) -> Name<'a> {
    Name {
        namespace: Some(namespace),
        prefix,
        local,
    }
}

fn plain(local: &str) -> Name<'_> {
    Name {
        namespace: None,
        prefix: "",
        local,
    }
}

/// Everything a writer that re-serialised would change.
const ODD: &str = concat!(
    "<?xml version='1.0'  encoding=\"UTF-8\"?>\r\n",
    "<!-- before -->\r\n",
    "<?mso-application progid=\"x\"?>\r\n",
    "<a:root xmlns:a = 'http://example.org/a'  xmlns='http://example.org/b' >\r\n",
    "  <a:item  id=\"1\"\tnote = 'say &quot;hi&quot; &#x41;' />\r\n",
    "  <![CDATA[<not a tag> & not an entity]]>\r\n",
    "  <!-- between <items> -->\r\n",
    "  <plain>text &amp; more</plain ><empty></empty>\r\n",
    "  <?pi data?>\r\n",
    "</a:root>\r\n",
    "<!-- after -->\r\n",
);

#[test]
fn unchanged_document_is_byte_identical() {
    let bom = "\u{FEFF}".to_owned() + ODD;
    for text in [ODD, bom.as_str()] {
        assert_eq!(parse(text).to_bytes(), text.as_bytes(), "{text:?}");
    }
    let utf16 = |unit: fn(u16) -> [u8; 2]| -> Vec<u8> {
        std::iter::once(0xFEFF)
            .chain(ODD.replace("UTF-8", "UTF-16").encode_utf16())
            .flat_map(unit)
            .collect()
    };
    for bytes in [utf16(u16::to_le_bytes), utf16(u16::to_be_bytes)] {
        assert_eq!(parse_bytes(&bytes).unwrap().to_bytes(), bytes);
    }
}

#[test]
fn what_is_read_is_decoded() {
    let doc = parse(ODD);
    let root = doc.root();
    assert_eq!(doc.name(root).namespace, Some(A));
    assert_eq!(doc.name(root).local, "root");
    let items: Vec<NodeId> = doc.children(root).collect();
    assert_eq!(items.len(), 3);
    assert_eq!(doc.attr(items[0], None, "note"), Some("say \"hi\" A"));
    // The default namespace applies to elements and never to attributes.
    assert_eq!(doc.name(items[1]).namespace, Some(B));
    assert_eq!(doc.text(items[1]), "text & more");
    // CDATA is text; comments and processing instructions are not. A line
    // break is read as a single newline.
    assert!(doc.text(root).contains("<not a tag> & not an entity\n"));
    assert!(!doc.text(root).contains("between"));
}

#[test]
fn one_attribute_changes_only_its_own_bytes() {
    let mut doc = parse(ODD);
    let item = child(&doc, doc.root(), 0);
    doc.set_attr(item, plain("note"), "new").unwrap();
    assert_eq!(
        written(&doc),
        ODD.replace("'say &quot;hi&quot; &#x41;'", "'new'")
    );
}

#[test]
fn unknown_elements_and_attributes_keep_their_order() {
    let source = concat!(
        r#"<a:r xmlns:a="http://example.org/a" xmlns:z="http://example.org/b">"#,
        r#"<a:known z:later="1" x="2" z:first="3"/><z:unknown z:k="v"><z:in/></z:unknown><a:known/>"#,
        "</a:r>",
    );
    let mut doc = parse(source);
    let known = child(&doc, doc.root(), 0);
    doc.set_attr(known, plain("x"), "9").unwrap();
    doc.set_attr(known, plain("added"), "n").unwrap();
    assert_eq!(
        written(&doc),
        source.replace(r#"x="2" z:first="3"/>"#, r#"x="9" z:first="3" added="n"/>"#)
    );
    doc.remove_attr(known, None, "added");
    doc.remove_attr(known, Some(B), "later");
    assert_eq!(
        written(&doc),
        source.replace(r#" z:later="1" x="2""#, r#" x="9""#)
    );
}

#[test]
fn an_inserted_node_declares_the_prefixes_it_needs() {
    let mut doc = parse(r#"<a:r xmlns:a="http://example.org/a"><a:x/></a:r>"#);
    let root = doc.root();
    // Bound already: nothing is declared again.
    let known = doc.create_element(name(A, "a", "known")).unwrap();
    doc.insert(root, 1, known).unwrap();
    // Not bound: declared where it is needed, for the element and for an
    // attribute of another namespace.
    let new = doc.create_element(name(B, "b", "new")).unwrap();
    doc.set_attr(new, name(MC, "mc", "Ignorable"), "b").unwrap();
    doc.insert(root, 2, new).unwrap();
    assert_eq!(
        written(&doc),
        concat!(
            r#"<a:r xmlns:a="http://example.org/a"><a:x/><a:known/>"#,
            r#"<b:new mc:Ignorable="b" xmlns:b="http://example.org/b""#,
            r#" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"/></a:r>"#,
        )
    );
}

#[test]
fn a_prefix_bound_to_another_name_is_declared_on_the_node() {
    let mut doc = parse(r#"<p:r xmlns:p="http://example.org/a" xmlns="http://example.org/b"/>"#);
    let root = doc.root();
    let shadowed = doc.create_element(name(B, "p", "x")).unwrap();
    doc.insert(root, 0, shadowed).unwrap();
    // No namespace, where the default one is in scope.
    let bare = doc.create_element(plain("y")).unwrap();
    doc.insert(root, 1, bare).unwrap();
    assert_eq!(
        written(&doc),
        concat!(
            r#"<p:r xmlns:p="http://example.org/a" xmlns="http://example.org/b">"#,
            r#"<p:x xmlns:p="http://example.org/b"/><y xmlns=""/></p:r>"#,
        )
    );
}

#[test]
fn a_moved_or_imported_node_takes_its_namespaces_with_it() {
    let source = concat!(
        r#"<r xmlns="http://example.org/a">"#,
        r#"<from xmlns:b="http://example.org/b"><b:moved b:k="1"><b:in/></b:moved></from><to/></r>"#,
    );
    let mut doc = parse(source);
    let from = child(&doc, doc.root(), 0);
    let to = child(&doc, doc.root(), 1);
    let moved = child(&doc, from, 0);
    doc.move_to(moved, to, 0).unwrap();
    assert_eq!(
        written(&doc),
        concat!(
            r#"<r xmlns="http://example.org/a"><from xmlns:b="http://example.org/b"></from>"#,
            r#"<to><b:moved b:k="1" xmlns:b="http://example.org/b"><b:in/></b:moved></to></r>"#,
        )
    );

    // Markup compatibility names prefixes in attribute values, which have to
    // stay bound where the element goes.
    let other = parse(concat!(
        r#"<o xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006""#,
        r#" xmlns:p14="http://example.org/p14" xmlns="http://example.org/a">"#,
        r#"<mc:AlternateContent><mc:Choice Requires="p14"><q/></mc:Choice></mc:AlternateContent></o>"#,
    ));
    let mut doc = parse(r#"<r xmlns="http://example.org/a"/>"#);
    let taken = doc.import(&other, child(&other, other.root(), 0));
    let root = doc.root();
    doc.insert(root, 0, taken).unwrap();
    let text = written(&doc);
    assert!(
        text.contains(r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006""#),
        "{text}"
    );
    assert!(
        text.contains(r#"xmlns:p14="http://example.org/p14""#),
        "{text}"
    );
    parse(&text);
}

#[test]
fn insert_keeps_the_text_around_the_other_elements() {
    let mut doc = parse("<r>\n  <a/>\n  <b/>\n</r>");
    let root = doc.root();
    let first = doc.create_element(plain("first")).unwrap();
    doc.insert(root, 0, first).unwrap();
    let last = doc.create_element(plain("last")).unwrap();
    doc.insert(root, 3, last).unwrap();
    assert_eq!(written(&doc), "<r>\n  <first/><a/>\n  <b/><last/>\n</r>");
    let b = child(&doc, root, 2);
    doc.remove(b).unwrap();
    assert_eq!(written(&doc), "<r>\n  <first/><a/>\n  <last/>\n</r>");
}

#[test]
fn text_replaces_the_characters_and_keeps_the_comments() {
    let mut doc = parse("<r><t>old<!-- c --> words</t><e/><p><t/></p></r>");
    let t = child(&doc, doc.root(), 0);
    doc.set_text(t, "new").unwrap();
    let e = child(&doc, doc.root(), 1);
    doc.set_text(e, "now").unwrap();
    assert_eq!(
        written(&doc),
        "<r><t>new<!-- c --></t><e>now</e><p><t/></p></r>"
    );
    // Text would replace the elements: the caller removes them first.
    let p = child(&doc, doc.root(), 2);
    assert!(matches!(
        doc.set_text(p, "x"),
        Err(OpcError::InvalidEdit { .. })
    ));
}

#[test]
fn entities_are_escaped_on_write() {
    let mut doc = parse(r#"<r a="1" b='2'/>"#);
    let root = doc.root();
    let value = "<a & \"b\" 'c'>\t\r\n";
    doc.set_attr(root, plain("a"), value).unwrap();
    doc.set_attr(root, plain("b"), value).unwrap();
    doc.set_text(root, "x < y & z > w ]]>\r\n").unwrap();
    assert_eq!(
        written(&doc),
        concat!(
            r#"<r a="&lt;a &amp; &quot;b&quot; 'c'>&#9;&#13;&#10;""#,
            r#" b='&lt;a &amp; "b" &apos;c&apos;>&#9;&#13;&#10;'>"#,
            "x &lt; y &amp; z &gt; w ]]&gt;&#13;\n</r>",
        )
    );
    let again = parse(&written(&doc));
    assert_eq!(again.attr(again.root(), None, "a"), Some(value));
    assert_eq!(again.attr(again.root(), None, "b"), Some(value));
    assert_eq!(again.text(again.root()), "x < y & z > w ]]>\r\n");
}

#[test]
fn what_would_break_the_file_is_refused() {
    let mut doc = parse("<r><a><b/></a></r>");
    let root = doc.root();
    let a = child(&doc, root, 0);
    let b = child(&doc, a, 0);
    let refused = |r: Result<(), OpcError>| {
        assert!(matches!(r, Err(OpcError::InvalidEdit { .. })), "{r:?}");
    };
    // Characters XML has no way to carry.
    for bad in ["\u{1}", "\u{B}", "\u{FFFF}"] {
        refused(doc.set_attr(a, plain("k"), bad));
        refused(doc.set_text(b, bad));
    }
    refused(doc.set_attr(a, plain("two words"), "v"));
    refused(doc.set_attr(a, plain("xmlns"), "v"));
    assert!(doc.create_element(plain("1st")).is_err());
    // A node inside itself, the root, and a node that already has a parent.
    refused(doc.move_to(a, b, 0));
    refused(doc.move_to(a, a, 0));
    refused(doc.move_to(root, a, 0));
    refused(doc.remove(root));
    refused(doc.insert(root, 0, b));
    assert_eq!(written(&doc), "<r><a><b/></a></r>");
}

#[test]
fn depth_over_the_limit_is_refused() {
    let limits = Limits {
        max_xml_depth: 8,
        ..Limits::default()
    };
    let nested = |n: usize| "<a>".repeat(n) + &"</a>".repeat(n);
    let parse = |text: String| XmlDoc::parse(Arc::from(text.as_bytes()), &limits);
    assert!(parse(nested(8)).is_ok());
    assert!(matches!(
        parse(nested(9)),
        Err(OpcError::TooLarge { what: "XML depth" })
    ));
    assert!(matches!(
        parse_bytes(nested(100_000).as_bytes()),
        Err(OpcError::TooLarge { what: "XML depth" })
    ));
}

#[test]
fn external_entities_are_refused() {
    for text in [
        r#"<!DOCTYPE r SYSTEM "file:///etc/passwd"><r/>"#,
        r#"<!DOCTYPE r [<!ENTITY e SYSTEM "file:///etc/passwd">]><r>&e;</r>"#,
        r#"<!DOCTYPE r [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;">]><r>&b;</r>"#,
        r#"<!DOCTYPE r><r/>"#,
        r#"<r>&undeclared;</r>"#,
    ] {
        assert!(
            matches!(
                parse_bytes(text.as_bytes()),
                Err(OpcError::Malformed { .. })
            ),
            "{text}"
        );
    }
}

#[test]
fn what_is_not_xml_is_refused_and_cut_input_never_panics() {
    for text in ["", "<a>", "<a></b>", "<a/><b/>", "<a x=1/>", "<p:a/>"] {
        assert!(parse_bytes(text.as_bytes()).is_err(), "{text:?}");
    }
    assert!(parse_bytes(&[0xFF, 0xFE, b'<']).is_err());
    assert!(parse_bytes(b"<a>\xFF</a>").is_err());
    for at in 0..ODD.len() {
        let _ = parse_bytes(&ODD.as_bytes()[..at]);
    }
}

#[test]
fn a_clone_shares_what_was_not_edited() {
    let source: std::sync::Arc<[u8]> = std::sync::Arc::from(&b"<a><b x=\"1\"/><c>text</c></a>"[..]);
    let before = XmlDoc::parse(source, &Limits::default()).unwrap();
    let mut after = before.clone();
    let table = after.bytes_beyond(&before);
    let c = after.children(after.root()).nth(1).unwrap();
    after.set_text(c, "other").unwrap();
    assert!(after.bytes_beyond(&before) > table);
    assert!(after.bytes_beyond(&before) < table + 512);
}

#[test]
fn a_renamed_element_is_written_under_its_new_name() {
    let source: std::sync::Arc<[u8]> =
        std::sync::Arc::from(&b"<x:a xmlns:x=\"u\"><x:end b=\"1\"><x:c/></x:end></x:a>"[..]);
    let mut doc = XmlDoc::parse(source, &Limits::default()).unwrap();
    let end = doc.children(doc.root()).next().unwrap();
    doc.rename(end, "rPr").unwrap();
    assert_eq!(
        doc.to_bytes(),
        b"<x:a xmlns:x=\"u\"><x:rPr b=\"1\"><x:c/></x:rPr></x:a>"
    );
}

#[test]
fn swept_elements_leave_the_document_as_it_was() {
    let source: std::sync::Arc<[u8]> = std::sync::Arc::from(&b"<a><b><c/></b><d/></a>"[..]);
    let mut doc = XmlDoc::parse(source, &Limits::default()).unwrap();
    let b = doc.children(doc.root()).next().unwrap();
    doc.remove(b).unwrap();
    doc.sweep();
    assert_eq!(doc.to_bytes(), b"<a><d/></a>");
}

#[test]
fn a_copy_of_a_large_document_costs_about_what_it_changes() {
    let source = format!("<a>{}</a>", "<b/>".repeat(10_000));
    let source: std::sync::Arc<[u8]> = std::sync::Arc::from(source.into_bytes());
    let before = XmlDoc::parse(source, &Limits::default()).unwrap();
    let mut after = before.clone();
    let last = after.children(after.root()).last().unwrap();
    after.set_text(last, "x").unwrap();
    // A flat table of 10 000 pointers alone would be 80 000 bytes.
    assert!(after.bytes_beyond(&before) < 4096);
}
