// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Enter splits a block into two elements and Backspace at a block's start
//! joins it to the one before (XHTML, EPUB 3.3 section 6.1).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use kernkraft_epub::{Book, BookOp, Caret, Changed, EpubError, Saved};

fn split(book: &mut Book, block: usize, at: usize) -> Result<Changed, EpubError> {
    let chapter = chapter_id(book, 0);
    book.apply(BookOp::Split { chapter, block, at })
}

fn join(book: &mut Book, block: usize) -> Result<Changed, EpubError> {
    let chapter = chapter_id(book, 0);
    book.apply(BookOp::Join { chapter, block })
}

fn set(book: &mut Book, block: usize, text: &str) {
    let chapter = chapter_id(book, 0);
    book.apply(BookOp::SetText {
        chapter,
        block,
        text: text.to_owned(),
    })
    .unwrap();
}

fn saved_body(fixture: &Fixture, book: &mut Book) -> String {
    assert_eq!(book.save(&[]).unwrap(), Saved::Written);
    let source = text_entry(&fixture.path, "OEBPS/ch.xhtml");
    assert!(source.starts_with(HEAD), "the head changed: {source}");
    assert!(source.ends_with(TAIL), "the end changed: {source}");
    source[HEAD.len()..source.len() - TAIL.len()].to_owned()
}

fn at(block: usize, offset: usize) -> Option<Caret> {
    Some(Caret { block, offset })
}

/// Splits `block` of `body` at byte `place` and expects the body, the texts
/// and the caret given.
fn check_split(body: &str, block: usize, place: usize, saved: &str, shown: &[&str], caret: usize) {
    let (fixture, mut book) = one(body);
    let changed = split(&mut book, block, place).unwrap();
    assert_eq!(texts(&blocks(&book, 0)), shown, "{body}");
    assert_eq!(changed.caret, at(caret, 0), "{body}");
    assert_eq!(saved_body(&fixture, &mut book), saved, "{body}");
    assert_eq!(texts(&blocks(&open(&fixture.path), 0)), shown, "{body}");
}

#[test]
fn a_paragraph_splits_in_two_and_the_markup_is_closed_and_opened_again() {
    check_split(
        "<p class=\"x\" id=\"a\">Hello <b>wide world</b></p>",
        0,
        10,
        "<p class=\"x\" id=\"a\">Hello <b>wide</b></p><p class=\"x\"><b> world</b></p>",
        &["Hello wide", "world"],
        1,
    );
}

#[test]
fn a_split_at_the_edge_of_markup_leaves_no_empty_element() {
    check_split(
        "<p><b>He</b>llo</p>",
        0,
        2,
        "<p><b>He</b></p><p>llo</p>",
        &["He", "llo"],
        1,
    );
    check_split(
        "<p>He<i>llo</i></p>",
        0,
        2,
        "<p>He</p><p><i>llo</i></p>",
        &["He", "llo"],
        1,
    );
}

#[test]
fn enter_at_the_end_opens_an_empty_paragraph_to_type_in() {
    let (fixture, mut book) = one("<p class=\"x\">One</p>");
    let changed = split(&mut book, 0, 3).unwrap();
    assert_eq!(changed.caret, at(1, 0));
    assert_eq!(texts(&blocks(&book, 0)), ["One", ""]);
    set(&mut book, 1, "two");
    assert_eq!(texts(&blocks(&book, 0)), ["One", "two"]);
    assert_eq!(
        saved_body(&fixture, &mut book),
        "<p class=\"x\">One</p><p class=\"x\">two<br/></p>"
    );
    assert_eq!(texts(&blocks(&open(&fixture.path), 0)), ["One", "two"]);
}

#[test]
fn enter_at_the_start_puts_an_empty_paragraph_before() {
    check_split(
        "<p class=\"x\">One</p>",
        0,
        0,
        "<p class=\"x\"><br/></p><p class=\"x\">One</p>",
        &["", "One"],
        1,
    );
}

#[test]
fn enter_twice_leaves_an_empty_line_between() {
    let (fixture, mut book) = one("<p>One</p>");
    split(&mut book, 0, 3).unwrap();
    let changed = split(&mut book, 1, 0).unwrap();
    assert_eq!(changed.caret, at(2, 0));
    assert_eq!(texts(&blocks(&book, 0)), ["One", "", ""]);
    assert_eq!(
        saved_body(&fixture, &mut book),
        "<p>One</p><p><br/></p><p><br/></p>"
    );
    assert_eq!(texts(&blocks(&open(&fixture.path), 0)), ["One", "", ""]);
}

#[test]
fn a_heading_gives_a_paragraph_after_it_and_a_heading_when_cut_through() {
    check_split(
        "<h2 class=\"t\">Title</h2>",
        0,
        5,
        "<h2 class=\"t\">Title</h2><p><br/></p>",
        &["Title", ""],
        1,
    );
    check_split(
        "<h2>Title</h2>",
        0,
        2,
        "<h2>Ti</h2><h2>tle</h2>",
        &["Ti", "tle"],
        1,
    );
}

#[test]
fn a_list_item_gives_another_item() {
    check_split(
        "<ul><li>ab</li></ul>",
        0,
        1,
        "<ul><li>a</li><li>b</li></ul>",
        &["a", "b"],
        1,
    );
    check_split(
        "<ol><li value=\"3\">ab</li></ol>",
        0,
        2,
        "<ol><li value=\"3\">ab</li><li><br/></li></ol>",
        &["ab", ""],
        1,
    );
}

#[test]
fn text_in_a_container_is_split_into_paragraphs_inside_it() {
    check_split(
        "<table><tr><td>ab</td></tr></table>",
        0,
        1,
        "<table><tr><td><p>a</p><p>b</p></td></tr></table>",
        &["a", "b"],
        1,
    );
    check_split("ab", 0, 1, "<p>a</p><p>b</p>", &["a", "b"], 1);
    check_split(
        "<div class=\"v\">ab</div>",
        0,
        2,
        "<div class=\"v\"><p>ab</p><p><br/></p></div>",
        &["ab", ""],
        1,
    );
}

#[test]
fn a_link_cut_through_is_two_links_and_a_cdata_section_stays_whole() {
    check_split(
        "<p><a href=\"x\" id=\"k\">ab</a></p>",
        0,
        1,
        "<p><a href=\"x\" id=\"k\">a</a></p><p><a href=\"x\">b</a></p>",
        &["a", "b"],
        1,
    );
    check_split(
        "<p><![CDATA[ab]]></p>",
        0,
        1,
        "<p><![CDATA[a]]></p><p><![CDATA[b]]></p>",
        &["a", "b"],
        1,
    );
}

#[test]
fn enter_in_preformatted_text_is_a_new_line() {
    let (fixture, mut book) = one("<pre>ab</pre>");
    let changed = split(&mut book, 0, 1).unwrap();
    assert_eq!(changed.caret, at(0, 2));
    assert_eq!(texts(&blocks(&book, 0)), ["a\nb"]);
    assert_eq!(saved_body(&fixture, &mut book), "<pre>a\nb</pre>");
}

#[test]
fn a_paragraph_emptied_of_its_text_still_splits() {
    let (_fixture, mut book) = one("<p>One</p><p>two</p>");
    set(&mut book, 1, "");
    let changed = split(&mut book, 1, 0).unwrap();
    assert_eq!(changed.caret, at(2, 0));
    assert_eq!(texts(&blocks(&book, 0)), ["One", "", ""]);
}

#[test]
fn what_was_typed_elsewhere_is_kept_by_a_split() {
    let (fixture, mut book) = one("<p>One</p><p>two</p>");
    set(&mut book, 0, "Once upon");
    split(&mut book, 1, 1).unwrap();
    assert_eq!(texts(&blocks(&book, 0)), ["Once upon", "t", "wo"]);
    assert_eq!(
        saved_body(&fixture, &mut book),
        "<p>Once upon</p><p>t</p><p>wo</p>"
    );
}

#[test]
fn a_new_paragraph_can_become_a_heading_before_anything_is_typed() {
    let (_fixture, mut book) = one("<p>One</p><p>two</p>");
    split(&mut book, 1, 3).unwrap();
    set(&mut book, 0, "Once");
    let chapter = chapter_id(&book, 0);
    book.apply(BookOp::SetKind {
        chapter,
        block: 2,
        heading: Some(1),
    })
    .unwrap();
    assert_eq!(texts(&blocks(&book, 0)), ["Once", "two", ""]);
}

#[test]
fn a_split_is_one_step_of_undo() {
    let (_fixture, mut book) = one("<p>ab</p>");
    split(&mut book, 0, 1).unwrap();
    book.undo().unwrap();
    assert_eq!(texts(&blocks(&book, 0)), ["ab"]);
    assert!(!book.is_modified());
    book.redo().unwrap();
    assert_eq!(texts(&blocks(&book, 0)), ["a", "b"]);
}

#[test]
fn places_that_cannot_be_split_are_refused_and_nothing_changes() {
    for (body, place) in [
        ("<p><ruby>ab<rt>x</rt></ruby></p>", 1),
        ("<p>é</p>", 1),
        ("<p>ab</p>", 3),
    ] {
        let (_fixture, mut book) = one(body);
        assert!(split(&mut book, 0, place).is_err(), "{body}");
        assert!(!book.is_modified(), "{body}");
    }
}

/// Joins `block` of `body` to the one before and expects the body, the texts
/// and the caret given.
fn check_join(body: &str, block: usize, saved: &str, shown: &[&str], caret: Option<Caret>) {
    let (fixture, mut book) = one(body);
    let changed = join(&mut book, block).unwrap();
    assert_eq!(texts(&blocks(&book, 0)), shown, "{body}");
    assert_eq!(changed.caret, caret, "{body}");
    assert_eq!(saved_body(&fixture, &mut book), saved, "{body}");
}

#[test]
fn backspace_at_a_start_joins_the_paragraph_to_the_one_before() {
    check_join(
        "<p>One</p><p>two</p>",
        1,
        "<p>Onetwo</p>",
        &["Onetwo"],
        at(0, 3),
    );
    check_join(
        "<h1>One </h1><p><b>two</b></p>",
        1,
        "<h1>One <b>two</b></h1>",
        &["One two"],
        at(0, 4),
    );
}

#[test]
fn a_joined_paragraph_keeps_the_place_links_lead_to() {
    check_join(
        "<p>One</p><p class=\"y\" id=\"b\" lang=\"fr\">deux</p>",
        1,
        "<p>One<span id=\"b\" lang=\"fr\">deux</span></p>",
        &["Onedeux"],
        at(0, 3),
    );
}

#[test]
fn an_empty_paragraph_goes_when_joined() {
    check_join(
        "<p>One</p><p><br/></p>",
        1,
        "<p>One</p>",
        &["One"],
        at(0, 3),
    );
    check_join(
        "<p><br/></p><p>One</p>",
        1,
        "<p>One</p>",
        &["One"],
        at(0, 0),
    );
}

#[test]
fn list_items_join_and_an_emptied_list_goes() {
    check_join(
        "<ul><li>a</li><li>b</li></ul>",
        1,
        "<ul><li>ab</li></ul>",
        &["ab"],
        at(0, 1),
    );
    check_join(
        "<ul><li>a</li></ul><p>b</p>",
        1,
        "<ul><li>ab</li></ul>",
        &["ab"],
        at(0, 1),
    );
    check_join(
        "<p>a</p><ul><li>b</li></ul>",
        1,
        "<p>ab</p>",
        &["ab"],
        at(0, 1),
    );
}

#[test]
fn joins_that_would_break_the_book_are_refused_and_nothing_changes() {
    for (body, block) in [
        ("<p>a</p>", 0),
        ("<p>a</p><img src=\"x.png\" alt=\"\"/><p>b</p>", 2),
        ("<table><tr><td>a</td><td>b</td></tr></table>", 1),
        ("<table><tr><td>a</td></tr></table><p>b</p>", 1),
        ("<pre>a</pre><p>b</p>", 1),
        ("<p>a</p><ul><li>b<ul><li>c</li></ul></li></ul>", 1),
    ] {
        let (_fixture, mut book) = one(body);
        assert!(join(&mut book, block).is_err(), "{body}");
        assert!(!book.is_modified(), "{body}");
    }
}

#[test]
fn a_new_book_is_written_in_paragraphs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.epub");
    let mut book = Book::create(
        &path,
        kernkraft_epub::NewBook {
            title: "T".to_owned(),
            author: "A".to_owned(),
            language: "en".to_owned(),
            chapter_title: "One".to_owned(),
        },
    )
    .unwrap();
    let empty = blocks(&book, 0).len() - 1;
    set(&mut book, empty, "First.");
    let changed = split(&mut book, empty, 6).unwrap();
    set(&mut book, changed.caret.unwrap().block, "Second.");
    assert_eq!(book.save(&[]).unwrap(), Saved::Written);
    let shown = texts(&blocks(&open(&path), 0));
    assert_eq!(shown[shown.len() - 2..], ["First.", "Second."]);
}

/// Whatever the markup, a split either is refused or keeps every character,
/// and joining the two again gives the words back.
#[test]
fn every_place_splits_and_joins_back_or_is_refused() {
    let bodies = [
        "<p>a b<b> c<i>d </i>e</b> f</p>",
        "<p> a&amp;b<br/>c<a href=\"x\"><sup>1</sup></a> <img src=\"i.png\" alt=\"\"/> d</p>",
        "<div><h1>He</h1>\n  <p>x &eacute; y</p>\n  <ul>\n    <li>one</li>\n    <li>two</li>\n  </ul></div>",
        "<blockquote>quoted <em>words</em></blockquote><p><![CDATA[p < q]]> r</p>",
        "<table><caption>c d</caption><tr><th>h</th><td>u <code>v</code></td></tr></table>",
    ];
    let joined = |book: &Book| {
        texts(&blocks(book, 0))
            .concat()
            .split_whitespace()
            .collect::<String>()
    };
    let mut split_made = 0;
    for body in bodies {
        let (_fixture, mut book) = one(body);
        let words = joined(&book);
        for (block, shown) in blocks(&book, 0).iter().enumerate() {
            for place in 0..=shown.text.len() {
                let Ok(changed) = split(&mut book, block, place) else {
                    continue;
                };
                split_made += 1;
                assert_eq!(joined(&book), words, "{body} at {block}, {place}");
                let caret = changed.caret.unwrap();
                if caret.block > block && join(&mut book, caret.block).is_ok() {
                    assert_eq!(joined(&book), words, "{body} at {block}, {place}");
                    book.undo().unwrap();
                }
                book.undo().unwrap();
                assert!(!book.is_modified(), "{body} at {block}, {place}");
            }
        }
    }
    assert!(split_made > 50, "{split_made}");
}

/// A paragraph emptied of its words may still hold a picture or an anchor,
/// which joining must not take with it.
#[test]
fn a_join_that_would_remove_more_than_text_is_refused() {
    for body in [
        "<p>A</p><p><img src=\"fig.png\" alt=\"f\"/> Caption</p>",
        "<p>A</p><p><a id=\"page12\"></a>Caption</p>",
        "<p>A</p><p id=\"here\">Caption</p>",
    ] {
        let (_fixture, mut book) = one(body);
        set(&mut book, 1, "");
        let joined = join(&mut book, 1);
        assert!(
            matches!(joined, Err(EpubError::Refused(_))),
            "{body}: {joined:?}"
        );
    }
}

#[test]
fn an_edit_keeps_the_bytes_of_the_package_that_cannot_be_decoded() {
    let mut parts = entries(&[("a.xhtml", &xhtml("<p>one</p>"))]);
    let opf = parts
        .iter_mut()
        .find(|(name, _)| name.ends_with(".opf"))
        .unwrap();
    let text = String::from_utf8(opf.1.clone()).unwrap();
    let at = text.find("<dc:identifier").unwrap();
    // A Latin-1 copyright sign in a file that says nothing, so UTF-8.
    let mut bytes = text.as_bytes()[..at].to_vec();
    bytes.extend(b"<dc:rights>\xA9 me</dc:rights>");
    bytes.extend(&text.as_bytes()[at..]);
    let name = opf.0.clone();
    opf.1 = bytes;
    let fixture = written(&parts);
    let mut book = open(&fixture.path);
    book.apply(BookOp::SetMetadata {
        title: Some("Renamed".to_string()),
        authors: None,
        language: None,
    })
    .unwrap();
    book.save(&[]).unwrap();
    let saved = entry(&fixture.path, &name);
    assert!(saved.windows(4).any(|w| w == b"\xA9 me"));
    assert!(saved.windows(7).any(|w| w == b"Renamed"));
}
