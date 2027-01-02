// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Find and replace over every chapter, and looks given to text and taken
//! from it. The find cases are Kern Android's, carried over.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use kernkraft_epub::{Book, BookOp, EpubError, FindOptions, Match, NewBook, Style};

fn book() -> (Fixture, Book) {
    let fixture = written(&entries(&[
        ("ch1.xhtml", "<p>A cat.</p><p>No match.</p>"),
        ("ch2.xhtml", "<p><b>cat</b> and Cat</p><p>concatenate</p>"),
    ]));
    let book = open(&fixture.path);
    (fixture, book)
}

fn places(found: &[Match]) -> Vec<(String, usize, usize)> {
    found
        .iter()
        .map(|m| (m.chapter.clone(), m.block, m.from))
        .collect()
}

const ANY: FindOptions = FindOptions {
    match_case: false,
    whole_word: false,
};
const WORD: FindOptions = FindOptions {
    match_case: false,
    whole_word: true,
};

#[test]
fn every_chapter_is_searched_in_order() {
    let (_fixture, book) = book();
    let found = book.find("cat", ANY).unwrap();
    let c = |id: &str, block, from| (id.to_owned(), block, from);
    assert_eq!(
        places(&found),
        [c("c0", 0, 2), c("c1", 0, 0), c("c1", 0, 8), c("c1", 1, 3)]
    );
    assert_eq!(book.find("cat", WORD).unwrap().len(), 3);
    let exact = FindOptions {
        match_case: true,
        whole_word: true,
    };
    assert_eq!(book.find("Cat", exact).unwrap().len(), 1);
    assert!(book.find("", ANY).unwrap().is_empty());
}

#[test]
fn replacing_one_match_edits_a_chapter_that_is_not_first() {
    let (_fixture, mut book) = book();
    let found = book.find("cat", WORD).unwrap();
    book.replace(&found[1..2], "owl").unwrap();
    assert_eq!(texts(&blocks(&book, 1))[0], "owl and Cat");
    assert_eq!(texts(&blocks(&book, 0))[0], "A cat.");
}

#[test]
fn replacing_all_covers_every_chapter_in_one_step() {
    let (fixture, mut book) = book();
    let found = book.find("cat", WORD).unwrap();
    let changed = book.replace(&found, "owl").unwrap();
    assert_eq!(changed.chapters, ["c0", "c1"]);
    assert_eq!(texts(&blocks(&book, 0))[0], "A owl.");
    assert_eq!(texts(&blocks(&book, 1)), ["owl and owl", "concatenate"]);
    book.save(&[]).unwrap();
    assert!(text_entry(&fixture.path, "OEBPS/ch2.xhtml").contains("<p><b>owl</b> and owl</p>"));
    book.undo().unwrap();
    assert_eq!(texts(&blocks(&book, 0))[0], "A cat.");
    assert_eq!(texts(&blocks(&book, 1))[0], "cat and Cat");
    assert!(book.undo().is_none());
}

#[test]
fn a_replacement_that_fails_changes_nothing() {
    let (_fixture, mut book) = book();
    let mut found = book.find("cat", WORD).unwrap();
    found.push(Match {
        found: None,
        chapter: "c1".to_owned(),
        block: 1,
        from: 40,
        to: 43,
    });
    assert!(matches!(
        book.replace(&found, "owl"),
        Err(EpubError::BadValue(_))
    ));
    assert!(!book.is_modified());
}

fn format(book: &mut Book, span: std::ops::Range<usize>, style: Style, on: bool) {
    let chapter = chapter_id(book, 0);
    book.apply(BookOp::Format {
        chapter,
        block: 0,
        from: span.start,
        to: span.end,
        style,
        on,
    })
    .unwrap();
}

fn body(book: &Book) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.epub");
    book.clone().save_copy(&path, false, &[]).unwrap();
    let source = text_entry(&path, "OEBPS/ch.xhtml");
    source[HEAD.len()..source.len() - TAIL.len()].to_owned()
}

#[test]
fn a_look_is_given_around_the_text_and_elements_stay_whole() {
    let (_fixture, mut book) = one("<p>one <em>two</em> three</p>");
    format(&mut book, 0..13, Style::Bold, true);
    assert_eq!(
        body(&book),
        "<p><b>one </b><em><b>two</b></em><b> three</b></p>"
    );
    let runs = &blocks(&book, 0)[0].runs;
    assert!(runs.iter().all(|r| r.looks.bold));
    // Giving it again changes nothing.
    format(&mut book, 4..7, Style::Bold, true);
    assert_eq!(
        body(&book),
        "<p><b>one </b><em><b>two</b></em><b> three</b></p>"
    );
}

#[test]
fn a_look_is_taken_from_the_middle_of_an_element_by_splitting_it() {
    let (_fixture, mut book) = one("<p><strong id=\"s\">bold text here</strong></p>");
    format(&mut book, 5..9, Style::Bold, false);
    assert_eq!(
        body(&book),
        "<p><strong id=\"s\">bold </strong>text<strong> here</strong></p>"
    );
    let bold: Vec<bool> = blocks(&book, 0)[0]
        .runs
        .iter()
        .map(|r| r.looks.bold)
        .collect();
    assert_eq!(bold, [true, false, true]);
}

#[test]
fn a_look_is_taken_from_the_whole_or_an_end_without_empty_elements() {
    let (_fixture, mut book) = one("<p><i>slanted</i> text</p>");
    format(&mut book, 0..7, Style::Italic, false);
    assert_eq!(body(&book), "<p>slanted text</p>");
    let (_fixture, mut book) = one("<p><u>under<a href=\"x\">lined</a></u></p>");
    format(&mut book, 3..10, Style::Underline, false);
    assert_eq!(body(&book), "<p><u>und</u>er<a href=\"x\">lined</a></p>");
}

#[test]
fn styles_are_one_step_and_text_edits_go_on_over_them() {
    let (fixture, mut book) = one("<p>plain words</p>");
    let chapter = chapter_id(&book, 0);
    book.apply(BookOp::SetText {
        chapter: chapter.clone(),
        block: 0,
        text: "plain new words".to_owned(),
    })
    .unwrap();
    format(&mut book, 6..9, Style::Strike, true);
    assert_eq!(body(&book), "<p>plain <s>new</s> words</p>");
    book.apply(BookOp::SetText {
        chapter,
        block: 0,
        text: "plain old words".to_owned(),
    })
    .unwrap();
    assert_eq!(body(&book), "<p>plain <s>old</s> words</p>");
    for _ in 0..3 {
        book.undo().unwrap();
    }
    assert!(!book.is_modified());
    book.save(&[]).unwrap();
    assert!(text_entry(&fixture.path, "OEBPS/ch.xhtml").contains("<p>plain words</p>"));
}

#[test]
fn a_range_that_cuts_a_letter_is_refused() {
    let (_fixture, mut book) = one("<p>é</p>");
    let chapter = chapter_id(&book, 0);
    let refused = book.apply(BookOp::Format {
        chapter,
        block: 0,
        from: 0,
        to: 1,
        style: Style::Bold,
        on: true,
    });
    assert!(matches!(refused, Err(EpubError::BadValue(_))));
}

#[test]
fn a_paragraph_becomes_a_heading_and_back() {
    let (_fixture, mut book) = one("<p class=\"x\">Title</p><ul><li>item</li></ul>");
    let chapter = chapter_id(&book, 0);
    let kind = |heading| BookOp::SetKind {
        chapter: chapter.clone(),
        block: 0,
        heading,
    };
    book.apply(kind(Some(2))).unwrap();
    assert_eq!(
        body(&book),
        "<h2 class=\"x\">Title</h2><ul><li>item</li></ul>"
    );
    book.apply(kind(None)).unwrap();
    assert_eq!(
        body(&book),
        "<p class=\"x\">Title</p><ul><li>item</li></ul>"
    );
    assert!(book.apply(kind(Some(7))).is_err());
    let item = BookOp::SetKind {
        chapter,
        block: 1,
        heading: Some(1),
    };
    assert!(matches!(book.apply(item), Err(EpubError::Refused(_))));
}

#[test]
fn a_replace_of_words_that_have_changed_is_refused() {
    let mut matches = vec![Match {
        chapter: "chapter-1".to_string(),
        block: 1,
        from: 0,
        to: 1,
        found: Some("\u{1}".to_string()),
    }];
    let dir = tempfile::tempdir().unwrap();
    let new = NewBook {
        title: "Book".to_string(),
        author: "Author".to_string(),
        language: "en".to_string(),
        chapter_title: "One".to_string(),
    };
    let mut book = Book::create(&dir.path().join("book.epub"), new).unwrap();
    matches[0].chapter = book.chapters()[0].id.clone();
    matches[0].block = 0;
    assert!(matches!(
        book.replace(&matches, "x"),
        Err(EpubError::BadValue(_))
    ));
}
