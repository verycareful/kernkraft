// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Opening books and reading their chapters.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use kernkraft_epub::{Block, BlockKind, Book, CellPlace, EpubError, Limits};
use kernkraft_fs::NoProgress;

fn refused(entries: &[(String, Vec<u8>)]) -> EpubError {
    let fixture = written(entries);
    match Book::open(&fixture.path, &Limits::default(), &NoProgress) {
        Ok(_) => panic!("the book opened"),
        Err(error) => error,
    }
}

#[test]
fn title_spine_toc_and_blocks_are_read() {
    let fixture = written(&entries(&[
        (
            "ch1.xhtml",
            "<h1>Chapter One</h1><p>Hello world.</p><p>Second para.</p>",
        ),
        ("ch2.xhtml", "<p>Chapter two text.</p>"),
    ]));
    let book = open(&fixture.path);
    assert_eq!(book.title(), "Test Book");
    assert_eq!(book.language(), "en");
    let titles: Vec<&str> = book.chapters().iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, ["Label 0", "Label 1"]);
    assert_eq!(book.chapters()[1].path, "OEBPS/ch2.xhtml");
    let first = blocks(&book, 0);
    assert_eq!(
        texts(&first),
        ["Chapter One", "Hello world.", "Second para."]
    );
    assert_eq!(first[0].kind, BlockKind::Heading(1));
    assert_eq!(first[1].kind, BlockKind::Paragraph);
}

#[test]
fn the_nav_document_names_chapters_before_the_ncx() {
    let mut all = entries(&[("ch1.xhtml", "<p>a</p>")]);
    let opf = String::from_utf8(all[2].1.clone()).unwrap().replace(
        "<manifest>",
        "<manifest><item id=\"nav\" href=\"nav/nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>",
    );
    all[2].1 = opf.into_bytes();
    all.push((
        "OEBPS/nav/nav.xhtml".to_owned(),
        xhtml("<nav epub:type=\"toc\"><ol><li><a href=\"../ch1.xhtml#top\">From <b>nav</b></a></li></ol></nav>")
            .into_bytes(),
    ));
    let fixture = written(&all);
    assert_eq!(open(&fixture.path).chapters()[0].title, "From nav");
}

#[test]
fn drm_is_refused_by_name() {
    let method = |algorithm: &str| {
        format!(
            "<encryption xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\" \
             xmlns:enc=\"http://www.w3.org/2001/04/xmlenc#\"><enc:EncryptedData>\
             <enc:EncryptionMethod Algorithm=\"{algorithm}\"/></enc:EncryptedData></encryption>"
        )
        .into_bytes()
    };
    for (file, data, name) in [
        (
            "META-INF/encryption.xml",
            method("http://www.w3.org/2001/04/xmlenc#aes256-cbc"),
            "encrypted",
        ),
        ("META-INF/rights.xml", b"<rights/>".to_vec(), "Adobe"),
        ("META-INF/license.lcpl", b"{}".to_vec(), "Readium"),
        ("META-INF/sinf.xml", b"<sinf/>".to_vec(), "Apple"),
    ] {
        let mut all = entries(&[("ch.xhtml", "<p>a</p>")]);
        all.push((file.to_owned(), data));
        let error = refused(&all);
        assert!(matches!(error, EpubError::Drm(_)), "{file}: {error}");
        assert!(error.to_string().contains(name), "{file}: {error}");
    }
}

#[test]
fn font_obfuscation_alone_is_not_drm() {
    for algorithm in [
        "http://www.idpf.org/2008/embedding",
        "http://ns.adobe.com/pdf/enc#RC",
    ] {
        let mut all = entries(&[("ch.xhtml", "<p>a</p>")]);
        all.push((
            "META-INF/encryption.xml".to_owned(),
            format!(
                "<encryption><EncryptedData><EncryptionMethod Algorithm=\"{algorithm}\"/>\
                 <CipherData><CipherReference URI=\"OEBPS/f.ttf\"/></CipherData></EncryptedData></encryption>"
            )
            .into_bytes(),
        ));
        let fixture = written(&all);
        open(&fixture.path);
    }
}

#[test]
fn a_block_reads_in_the_direction_of_the_nearest_dir() {
    let direction = |html: &str| {
        let mut all = entries(&[("ch.xhtml", "")]);
        all.last_mut().unwrap().1 = html.as_bytes().to_vec();
        let fixture = written(&all);
        let book = open(&fixture.path);
        blocks(&book, 0).iter().map(|b| b.rtl).collect::<Vec<_>>()
    };
    assert_eq!(
        direction("<html dir=\"rtl\"><body><p>a</p><p dir=\"ltr\">b</p><div dir=\"auto\"><p>c</p></div><div dir=\"bad\"><p>d</p></div></body></html>"),
        [Some(true), Some(false), None, Some(true)]
    );
    assert_eq!(
        direction("<html dir=\"ltr\"><body dir=\"RTL\"><p>a</p></body></html>"),
        [Some(true)]
    );
    assert_eq!(direction("<html><body><p>a</p></body></html>"), [None]);
    assert_eq!(
        direction("<html><body><p>a <span dir=\"rtl\">b</span></p></body></html>"),
        [None]
    );
}

#[test]
fn the_spine_says_which_way_the_pages_turn() {
    for (attribute, turned) in [
        (" page-progression-direction=\"rtl\"", Some(true)),
        (" page-progression-direction=\"ltr\"", Some(false)),
        (" page-progression-direction=\"default\"", None),
        ("", None),
    ] {
        let mut all = entries(&[("ch.xhtml", "<p>a</p>")]);
        let opf = String::from_utf8(all[2].1.clone()).unwrap().replace(
            "<spine toc=\"ncx\">",
            &format!("<spine toc=\"ncx\"{attribute}>"),
        );
        all[2].1 = opf.into_bytes();
        let fixture = written(&all);
        assert_eq!(
            open(&fixture.path).pages_right_to_left(),
            turned,
            "{attribute}"
        );
    }
}

#[test]
fn scripts_are_kept_and_never_returned() {
    let body = "<p>One</p><script type=\"text/javascript\">if (a<b) alert(\"<p>no</p>\")</script>\
                <style>p { }</style><template><p>no</p></template>";
    let (fixture, mut book) = one(body);
    assert_eq!(texts(&blocks(&book, 0)), ["One"]);
    let id = chapter_id(&book, 0);
    book.apply(kernkraft_epub::BookOp::SetText {
        chapter: id,
        block: 0,
        text: "Two".to_owned(),
    })
    .unwrap();
    book.save(&[]).unwrap();
    assert_eq!(
        text_entry(&fixture.path, "OEBPS/ch.xhtml"),
        xhtml(&body.replacen("One", "Two", 1))
    );
}

#[test]
fn lists_tables_quotes_and_preformatted_text_are_read() {
    let (_fixture, book) = one("<ul><li>Fruit<ol><li>Apple</li></ol></li></ul>\
         <blockquote><p>Said</p></blockquote>\
         <table><tr><th>H</th></tr><tr><td>a</td><td>b</td></tr></table>\
         <pre>x  y\n  z</pre><hr/><h3>End</h3>");
    let all = blocks(&book, 0);
    assert_eq!(
        texts(&all),
        [
            "Fruit",
            "Apple",
            "Said",
            "H",
            "a",
            "b",
            "x  y\n  z",
            "",
            "End"
        ]
    );
    let place = |block: &Block| block.list.map(|l| (l.level, l.ordered));
    assert_eq!(all[0].kind, BlockKind::ListItem);
    assert_eq!(place(&all[0]), Some((0, false)));
    assert_eq!(place(&all[1]), Some((1, true)));
    assert_eq!(all[2].kind, BlockKind::Paragraph);
    assert!(all[2].quote);
    let cell = |row, column, header| {
        Some(CellPlace {
            table: 0,
            row,
            column,
            header,
        })
    };
    assert_eq!(all[3].cell, cell(0, 0, true));
    assert_eq!(all[5].cell, cell(1, 1, false));
    assert_eq!(all[6].kind, BlockKind::Preformatted);
    assert_eq!(all[7].kind, BlockKind::Rule);
    assert_eq!(all[8].kind, BlockKind::Heading(3));
}

#[test]
fn runs_carry_the_look_of_their_elements() {
    let (_fixture, book) =
        one("<p>a <strong>b <em>c</em></strong> <a href=\"n.xhtml#1\">d</a><sup>2</sup></p>");
    let runs = &blocks(&book, 0)[0].runs;
    let seen: Vec<(&str, bool, bool, bool, Option<&str>)> = runs
        .iter()
        .map(|r| {
            (
                r.text.as_str(),
                r.looks.bold,
                r.looks.italic,
                r.looks.superscript,
                r.link.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("a ", false, false, false, None),
            ("b ", true, false, false, None),
            ("c", true, true, false, None),
            (" ", false, false, false, None),
            ("d", false, false, false, Some("n.xhtml#1")),
            ("2", false, false, true, None),
        ]
    );
}

#[test]
fn pictures_are_blocks_that_name_their_entry() {
    let mut all = entries(&[(
        "text/ch.xhtml",
        "<p><img src=\"../images/a%20b.png\" alt=\"A\"/></p>\
         <svg xmlns:xlink=\"http://www.w3.org/1999/xlink\"><image xlink:href=\"../images/c.jpg\"/></svg>\
         <p>Before <img src=\"http://example.invalid/x.png\"/> after</p>",
    )]);
    all.push(("OEBPS/images/a b.png".to_owned(), b"png".to_vec()));
    all.push(("OEBPS/images/c.jpg".to_owned(), b"jpg".to_vec()));
    let fixture = written(&all);
    let book = open(&fixture.path);
    let read = blocks(&book, 0);
    let pictures: Vec<(Option<String>, String)> = read
        .iter()
        .filter_map(|b| b.picture.as_ref().map(|p| (p.entry.clone(), p.alt.clone())))
        .collect();
    assert_eq!(
        pictures,
        [
            (Some("OEBPS/images/a b.png".to_owned()), "A".to_owned()),
            (Some("OEBPS/images/c.jpg".to_owned()), String::new()),
            (None, String::new()),
        ]
    );
    assert_eq!(texts(&read)[2], "Before after");
    let (bytes, _) = book.image("OEBPS/images/c.jpg").unwrap();
    assert_eq!(bytes, b"jpg");
    assert!(book.image("OEBPS/content.opf").is_err());
}

#[test]
fn a_file_that_is_no_book_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.epub");
    std::fs::write(&path, b"not a document").unwrap();
    let open = |path| Book::open(path, &Limits::default(), &NoProgress);
    assert!(matches!(open(&path), Err(EpubError::NotABook(_))));
    let no_container = [("mimetype".to_owned(), b"application/epub+zip".to_vec())];
    assert!(matches!(refused(&no_container), EpubError::NotABook(_)));
}

#[test]
fn every_block_of_the_sample_book_takes_a_letter_and_nothing_else_changes() {
    let sample = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/kern-sample.epub"
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.epub");
    std::fs::copy(sample, &path).unwrap();
    let chapters = open(&path).chapters().len();
    let mut edited = 0;
    for at in 0..chapters {
        let count = blocks(&open(&path), at).len();
        for block in 0..count {
            std::fs::copy(sample, &path).unwrap();
            let mut book = open(&path);
            let read = blocks(&book, at);
            if read[block].text.is_empty() {
                continue;
            }
            let chapter = chapter_id(&book, at);
            let name = book.chapters()[at].path.clone();
            let before = text_entry(&path, &name);
            book.apply(kernkraft_epub::BookOp::SetText {
                chapter,
                block,
                text: format!("{}\u{2603}", read[block].text),
            })
            .unwrap();
            book.save(&[]).unwrap();
            let after = text_entry(&path, &name);
            assert_eq!(after.replace('\u{2603}', ""), before, "{name} {block}");
            assert_eq!(after.len(), before.len() + '\u{2603}'.len_utf8());
            edited += 1;
        }
    }
    assert!(edited > 10);
}

#[test]
fn a_block_holds_the_ids_a_link_can_name() {
    let (_fixture, book) = one("<section id=\"part\"><h1 id=\"top\">One</h1></section>\
         <a id=\"before\"></a><p>Text <span id=\"inside\">here</span>.</p>\
         <ul><li><p>First</p><p>still first</p></li><li>Second</li></ul>\
         <div id=\"empty\"></div>");
    let found = blocks(&book, 0);
    assert_eq!(found[0].anchors, ["part", "top"]);
    assert_eq!(found[1].anchors, ["before", "inside"]);
    // An id after the last text lands on the last block.
    assert_eq!(found.last().unwrap().anchors, ["empty"]);
    let item = |at: usize| found[at].list.unwrap().item;
    assert_eq!(item(2), item(3));
    assert_ne!(item(3), item(4));
}

#[test]
fn the_contents_keep_their_nesting_and_anchors() {
    let mut all = entries(&[("ch1.xhtml", "<p>a</p>"), ("ch2.xhtml", "<p>b</p>")]);
    let opf = String::from_utf8(all[2].1.clone()).unwrap().replace(
        "<manifest>",
        "<manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>",
    );
    all[2].1 = opf.into_bytes();
    all.push((
        "OEBPS/nav.xhtml".to_owned(),
        xhtml(
            "<nav epub:type=\"toc\"><ol><li><a href=\"ch1.xhtml\">One</a><ol>\
             <li><a href=\"ch1.xhtml#part%202\">Within</a></li></ol></li>\
             <li><span>Unlinked</span><ol><li><a href=\"ch2.xhtml\">Two</a></li></ol></li></ol></nav>",
        )
        .into_bytes(),
    ));
    let fixture = written(&all);
    let contents = open(&fixture.path).table_of_contents().unwrap();
    let shown: Vec<_> = contents
        .iter()
        .map(|e| {
            (
                e.level,
                e.title.as_str(),
                e.path.as_deref(),
                e.anchor.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (0, "One", Some("OEBPS/ch1.xhtml"), None),
            (1, "Within", Some("OEBPS/ch1.xhtml"), Some("part 2")),
            (0, "Unlinked", None, None),
            (1, "Two", Some("OEBPS/ch2.xhtml"), None),
        ]
    );
}
