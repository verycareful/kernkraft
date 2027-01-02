// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Chapters, the two tables of contents kept in step, metadata and new books.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use kernkraft_epub::{BlockKind, Book, BookOp, EpubError, Limits, NewBook};
use kernkraft_fs::NoProgress;
use kernkraft_opc::Archive;

const NAV: &str = "<?xml version=\"1.0\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" \
xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>t</title></head><body>\n\
<nav epub:type=\"toc\">\n<ol>\n<li><a href=\"a.xhtml\">A</a></li>\n<li><a href=\"b.xhtml\">B</a></li>\n\
<li><a href=\"c.xhtml\">C</a></li>\n</ol>\n</nav>\n\
<nav epub:type=\"landmarks\"><ol><li><a href=\"b.xhtml\">Start</a></li></ol></nav>\n</body></html>";

/// Three chapters, a.xhtml, b.xhtml and c.xhtml, with a navigation document
/// and an NCX.
fn three() -> (Fixture, Book) {
    let mut all = entries(&[
        ("a.xhtml", "<p>a</p>"),
        ("b.xhtml", "<p>b</p>"),
        ("c.xhtml", "<p>c</p>"),
    ]);
    let opf = String::from_utf8(all[2].1.clone()).unwrap().replace(
        "</manifest>",
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/></manifest>",
    );
    all[2].1 = opf.into_bytes();
    all.push(("OEBPS/nav.xhtml".to_owned(), NAV.into()));
    let fixture = written(&all);
    let book = open(&fixture.path);
    (fixture, book)
}

fn saved(fixture: &Fixture, book: &mut Book) -> Book {
    book.save(&[]).unwrap();
    open(&fixture.path)
}

/// The hrefs of the toc nav, in order.
fn nav_order(path: &std::path::Path) -> Vec<String> {
    let nav = text_entry(path, "OEBPS/nav.xhtml");
    let toc = &nav[nav.find("epub:type=\"toc\"").unwrap()..];
    let toc = &toc[..toc.find("</nav>").unwrap()];
    attributes(toc, "href")
}

fn attributes(source: &str, name: &str) -> Vec<String> {
    let start = format!("{name}=\"");
    source
        .match_indices(&start)
        .map(|(at, _)| {
            let rest = &source[at + start.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .collect()
}

fn ncx(path: &std::path::Path) -> (Vec<String>, Vec<String>) {
    let ncx = text_entry(path, "OEBPS/toc.ncx");
    (attributes(&ncx, "src"), attributes(&ncx, "playOrder"))
}

fn names(book: &Book) -> Vec<(String, String)> {
    book.chapters()
        .iter()
        .map(|c| (c.path.clone(), c.title.clone()))
        .collect()
}

fn pair(path: &str, title: &str) -> (String, String) {
    (path.to_owned(), title.to_owned())
}

#[test]
fn moving_a_chapter_updates_spine_nav_and_ncx() {
    let (fixture, mut book) = three();
    let first = chapter_id(&book, 0);
    let changed = book
        .apply(BookOp::MoveChapter {
            chapter: first.clone(),
            to: 2,
        })
        .unwrap();
    assert!(changed.structure);
    let ids: Vec<&str> = book.chapters().iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["c1", "c2", first.as_str()]);
    let read = saved(&fixture, &mut book);
    assert_eq!(
        names(&read),
        [
            pair("OEBPS/b.xhtml", "B"),
            pair("OEBPS/c.xhtml", "C"),
            pair("OEBPS/a.xhtml", "A")
        ]
    );
    assert_eq!(nav_order(&fixture.path), ["b.xhtml", "c.xhtml", "a.xhtml"]);
    let (src, order) = ncx(&fixture.path);
    assert_eq!(src, ["b.xhtml", "c.xhtml", "a.xhtml"]);
    assert_eq!(order, ["1", "2", "3"]);
    // Back again, as one undo.
    book.undo().unwrap();
    assert_eq!(names(&book)[0], pair("OEBPS/a.xhtml", "A"));
}

#[test]
fn moving_up_puts_the_entries_before_the_chapter_that_follows() {
    let (fixture, mut book) = three();
    let last = chapter_id(&book, 2);
    book.apply(BookOp::MoveChapter {
        chapter: last,
        to: 0,
    })
    .unwrap();
    saved(&fixture, &mut book);
    assert_eq!(nav_order(&fixture.path), ["c.xhtml", "a.xhtml", "b.xhtml"]);
    assert_eq!(ncx(&fixture.path).0, ["c.xhtml", "a.xhtml", "b.xhtml"]);
}

#[test]
fn a_chapter_is_added_where_asked_and_can_be_written_in() {
    let (fixture, mut book) = three();
    let changed = book
        .apply(BookOp::AddChapter {
            at: 1,
            title: "New & old".to_owned(),
        })
        .unwrap();
    let id = changed.added.unwrap();
    assert_eq!(book.chapters()[1].id, id);
    assert_eq!(book.chapters()[1].title, "New & old");
    let read = book.blocks(&id).unwrap();
    assert_eq!(texts(&read), ["New & old", ""]);
    assert_eq!(read[1].kind, BlockKind::Paragraph);
    book.apply(BookOp::SetText {
        chapter: id.clone(),
        block: 1,
        text: "First words.\nMore.".to_owned(),
    })
    .unwrap();
    let again = saved(&fixture, &mut book);
    assert_eq!(
        texts(&again.blocks(&id).unwrap()),
        ["New & old", "First words.\nMore."]
    );
    let path = again.chapters()[1].path.clone();
    let file = path.strip_prefix("OEBPS/").unwrap().to_owned();
    assert_eq!(
        nav_order(&fixture.path),
        ["a.xhtml", file.as_str(), "b.xhtml", "c.xhtml"]
    );
    let (src, order) = ncx(&fixture.path);
    assert_eq!(src, ["a.xhtml", file.as_str(), "b.xhtml", "c.xhtml"]);
    assert_eq!(order, ["1", "2", "3", "4"]);
}

#[test]
fn a_chapter_added_at_the_end_is_last_in_both_tables() {
    let (fixture, mut book) = three();
    let id = book
        .apply(BookOp::AddChapter {
            at: 3,
            title: "End".to_owned(),
        })
        .unwrap()
        .added
        .unwrap();
    let again = saved(&fixture, &mut book);
    assert_eq!(again.chapters().last().unwrap().id, id);
    assert_eq!(nav_order(&fixture.path).len(), 4);
    assert!(nav_order(&fixture.path)[3].starts_with("chapter-"));
}

#[test]
fn renaming_changes_both_tables_and_not_the_chapter() {
    let (fixture, mut book) = three();
    let second = chapter_id(&book, 1);
    book.apply(BookOp::RenameChapter {
        chapter: second,
        title: "Bee <2>".to_owned(),
    })
    .unwrap();
    let before = entry(&fixture.path, "OEBPS/b.xhtml");
    let read = saved(&fixture, &mut book);
    assert_eq!(read.chapters()[1].title, "Bee <2>");
    assert!(text_entry(&fixture.path, "OEBPS/toc.ncx").contains("<text>Bee &lt;2&gt;</text>"));
    assert!(text_entry(&fixture.path, "OEBPS/nav.xhtml")
        .contains("<a href=\"b.xhtml\">Bee &lt;2&gt;</a>"));
    assert_eq!(entry(&fixture.path, "OEBPS/b.xhtml"), before);
}

#[test]
fn deleting_a_chapter_takes_it_out_of_everything_that_lists_it() {
    let (fixture, mut book) = three();
    let second = chapter_id(&book, 1);
    book.apply(BookOp::DeleteChapter { chapter: second })
        .unwrap();
    let read = saved(&fixture, &mut book);
    assert_eq!(
        names(&read),
        [pair("OEBPS/a.xhtml", "A"), pair("OEBPS/c.xhtml", "C")]
    );
    let nav = text_entry(&fixture.path, "OEBPS/nav.xhtml");
    assert!(!nav.contains("b.xhtml"), "{nav}");
    assert_eq!(
        ncx(&fixture.path),
        (
            vec!["a.xhtml".to_owned(), "c.xhtml".to_owned()],
            vec!["1".to_owned(), "2".to_owned()]
        )
    );
    let archive = Archive::open(&fixture.path, &Limits::default(), &NoProgress).unwrap();
    assert!(!archive.contains("OEBPS/b.xhtml"));
    assert!(!text_entry(&fixture.path, "OEBPS/content.opf").contains("b.xhtml"));
    book.undo().unwrap();
    assert_eq!(book.chapters().len(), 3);
    assert_eq!(texts(&blocks(&book, 1)), ["b"]);
}

#[test]
fn a_part_heading_over_a_deleted_chapter_keeps_its_other_entries() {
    let (fixture, _) = three();
    // c nests under b in the NCX and the nav.
    let ncx = String::from_utf8(entry(&fixture.path, "OEBPS/toc.ncx")).unwrap();
    let nested = ncx.replace(
        "<content src=\"b.xhtml\"/></navPoint>\n",
        "<content src=\"b.xhtml\"/>",
    );
    let nested = nested.replace(
        "<content src=\"c.xhtml\"/></navPoint>",
        "<content src=\"c.xhtml\"/></navPoint></navPoint>",
    );
    let nav = NAV.replace(
        "<li><a href=\"b.xhtml\">B</a></li>\n<li><a href=\"c.xhtml\">C</a></li>",
        "<li><a href=\"b.xhtml\">B</a><ol><li><a href=\"c.xhtml\">C</a></li></ol></li>",
    );
    let mut archive = Archive::open(&fixture.path, &Limits::default(), &NoProgress).unwrap();
    archive.set("OEBPS/toc.ncx", nested.into_bytes());
    archive.set("OEBPS/nav.xhtml", nav.into_bytes());
    write_bytes(&fixture.path, &archive.to_bytes(Some("mimetype")).unwrap());
    let mut book_two = open(&fixture.path);
    let second = chapter_id(&book_two, 1);
    book_two
        .apply(BookOp::DeleteChapter { chapter: second })
        .unwrap();
    let book = saved(&fixture, &mut book_two);
    assert_eq!(
        names(&book),
        [pair("OEBPS/a.xhtml", "A"), pair("OEBPS/c.xhtml", "C")]
    );
    assert_eq!(nav_order(&fixture.path), ["a.xhtml", "c.xhtml"]);
}

#[test]
fn the_last_chapter_and_the_contents_page_stay() {
    let (_fixture, mut book) = one("<p>a</p>");
    let only = chapter_id(&book, 0);
    assert!(matches!(
        book.apply(BookOp::DeleteChapter { chapter: only }),
        Err(EpubError::Refused(_))
    ));
    let sample = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/kern-sample.epub"
    );
    let mut book = open(std::path::Path::new(sample));
    let nav = book
        .chapters()
        .iter()
        .find(|c| c.path.ends_with("nav.xhtml"))
        .unwrap()
        .id
        .clone();
    assert!(matches!(
        book.apply(BookOp::DeleteChapter { chapter: nav }),
        Err(EpubError::Refused(_))
    ));
}

#[test]
fn metadata_is_set_and_the_rest_of_the_package_stays() {
    let (fixture, mut book) = three();
    let before = text_entry(&fixture.path, "OEBPS/content.opf");
    let changed = book
        .apply(BookOp::SetMetadata {
            title: Some("Better & Book".to_owned()),
            authors: Some(vec!["One".to_owned(), "Two".to_owned()]),
            language: Some("hi".to_owned()),
        })
        .unwrap();
    assert!(changed.metadata);
    let read = saved(&fixture, &mut book);
    assert_eq!(read.title(), "Better & Book");
    assert_eq!(read.authors(), ["One", "Two"]);
    assert_eq!(read.language(), "hi");
    let after = text_entry(&fixture.path, "OEBPS/content.opf");
    let manifest = |s: &str| s[s.find("<manifest>").unwrap()..].to_owned();
    assert_eq!(manifest(&after), manifest(&before));
    book.apply(BookOp::SetMetadata {
        title: None,
        authors: Some(vec![]),
        language: None,
    })
    .unwrap();
    assert_eq!(saved(&fixture, &mut book).authors(), Vec::<String>::new());
    assert!(book
        .apply(BookOp::SetMetadata {
            title: Some("  ".to_owned()),
            authors: None,
            language: None
        })
        .is_err());
    assert!(book
        .apply(BookOp::SetMetadata {
            title: None,
            authors: None,
            language: Some("e n".to_owned())
        })
        .is_err());
}

#[test]
fn a_new_book_has_what_epub_33_requires() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.epub");
    let new = NewBook {
        title: "A <Title>".to_owned(),
        author: "Someone".to_owned(),
        language: "en-GB".to_owned(),
        chapter_title: "Chapter 1".to_owned(),
    };
    let mut book = Book::create(&path, new.clone()).unwrap();
    assert!(
        Book::create(&path, new).is_err(),
        "a new book never replaces a file"
    );
    // Section 4.3.3: mimetype first, stored, with no extra field.
    let file = std::fs::read(&path).unwrap();
    assert_eq!(&file[..4], b"PK\x03\x04");
    assert_eq!(&file[8..10], [0, 0]);
    assert_eq!(&file[28..30], [0, 0]);
    assert_eq!(&file[30..58], b"mimetypeapplication/epub+zip");
    // Section 5.5.3 and 5.5.5: identifier, title, language, last modified.
    let opf = text_entry(&path, "EPUB/package.opf");
    for required in [
        "version=\"3.0\"",
        "unique-identifier=\"book-id\"",
        "<dc:identifier id=\"book-id\">urn:uuid:",
        "<dc:title>A &lt;Title&gt;</dc:title>",
        "<dc:language>en-GB</dc:language>",
        "property=\"dcterms:modified\"",
        "properties=\"nav\"",
    ] {
        assert!(opf.contains(required), "{required}: {opf}");
    }
    let modified = &opf[opf.find("dcterms:modified\">").unwrap() + 18..];
    let stamp = &modified[..modified.find('<').unwrap()];
    assert_eq!(stamp.len(), "2026-01-01T00:00:00Z".len(), "{stamp}");
    assert!(stamp.ends_with('Z'));
    // Section 7: a toc nav with a label for every entry.
    let nav = text_entry(&path, "EPUB/nav.xhtml");
    assert!(
        nav.contains("<nav epub:type=\"toc\">") && nav.contains(">Chapter 1</a>"),
        "{nav}"
    );
    assert_eq!(book.title(), "A <Title>");
    assert_eq!(book.authors(), ["Someone"]);
    assert_eq!(book.chapters().len(), 1);
    assert_eq!(book.chapters()[0].title, "Chapter 1");
    assert_eq!(texts(&blocks(&book, 0)), ["Chapter 1", ""]);
    // And it can be edited and saved again.
    let id = chapter_id(&book, 0);
    book.apply(BookOp::SetText {
        chapter: id.clone(),
        block: 1,
        text: "Hello".to_owned(),
    })
    .unwrap();
    book.save(&[]).unwrap();
    assert_eq!(
        texts(&open(&path).blocks(&id).unwrap()),
        ["Chapter 1", "Hello"]
    );
}

#[test]
fn a_book_of_epub_3_records_when_it_was_changed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.epub");
    let new = NewBook {
        title: "T".to_owned(),
        author: String::new(),
        language: "en".to_owned(),
        chapter_title: String::new(),
    };
    Book::create(&path, new).unwrap();
    let mut archive = Archive::open(&path, &Limits::default(), &NoProgress).unwrap();
    let opf = String::from_utf8(archive.read("EPUB/package.opf").unwrap().into_owned()).unwrap();
    let at = opf.find("dcterms:modified\">").unwrap() + 18;
    let old = opf.replacen(&opf[at..at + 20], "2001-02-03T04:05:06Z", 1);
    archive.set("EPUB/package.opf", old.into_bytes());
    write_bytes(&path, &archive.to_bytes(Some("mimetype")).unwrap());
    let mut book = open(&path);
    book.save(&[]).unwrap();
    assert!(
        text_entry(&path, "EPUB/package.opf").contains("2001-02-03T04:05:06Z"),
        "nothing changed"
    );
    let id = chapter_id(&book, 0);
    book.apply(BookOp::SetText {
        chapter: id,
        block: 0,
        text: "U".to_owned(),
    })
    .unwrap();
    book.save(&[]).unwrap();
    let after = text_entry(&path, "EPUB/package.opf");
    assert!(!after.contains("2001-02-03T04:05:06Z"), "{after}");
}

#[test]
fn a_new_title_reaches_the_ncx_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.epub");
    let new = NewBook {
        title: "Old".to_owned(),
        author: String::new(),
        language: "en".to_owned(),
        chapter_title: "One".to_owned(),
    };
    let mut book = Book::create(&path, new).unwrap();
    book.apply(BookOp::SetMetadata {
        title: Some("New & more".to_owned()),
        authors: None,
        language: None,
    })
    .unwrap();
    book.save(&[]).unwrap();
    let ncx = text_entry(&path, "EPUB/toc.ncx");
    assert!(
        ncx.contains("<docTitle><text>New &amp; more</text></docTitle>"),
        "{ncx}"
    );
}

#[test]
fn a_moved_chapter_keeps_its_nested_entries() {
    let nav = NAV.replace(
        "<li><a href=\"a.xhtml\">A</a></li>",
        "<li><a href=\"a.xhtml\">Part</a><ol><li><a href=\"a.xhtml#s\">Sub</a></li>\
<li><a href=\"c.xhtml\">Other</a></li></ol></li>",
    );
    let mut all = entries(&[("a.xhtml", "<p id=\"s\">a</p>"), ("b.xhtml", "<p>b</p>")]);
    let opf = String::from_utf8(all[2].1.clone()).unwrap().replace(
        "</manifest>",
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/></manifest>",
    );
    all[2].1 = opf.into_bytes();
    all.push(("OEBPS/nav.xhtml".to_owned(), nav.into()));
    let fixture = written(&all);
    let mut book = open(&fixture.path);
    let first = chapter_id(&book, 0);
    book.apply(BookOp::MoveChapter {
        chapter: first,
        to: 1,
    })
    .unwrap();
    saved(&fixture, &mut book);
    let nav = text_entry(&fixture.path, "OEBPS/nav.xhtml");
    let part = &nav[nav.find(">Part<").unwrap()..];
    let part = &part[..part.find("</ol>").unwrap()];
    let under = part
        .split_once("<ol")
        .map(|(_, list)| list)
        .unwrap_or_default();
    assert!(
        under.contains(">Sub<") && !under.contains(">Other<"),
        "{nav}"
    );
    assert_eq!(
        nav_order(&fixture.path),
        ["c.xhtml", "b.xhtml", "c.xhtml", "a.xhtml", "a.xhtml#s"]
    );
}
