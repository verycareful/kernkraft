// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text edits: what a save leaves in the file differs only where something
//! was edited. Kern Android's `EpubEditorSaveTest` and `EpubDocumentTest`
//! cases, carried over.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use kernkraft_epub::{Book, BookOp, EpubError, Question, Saved};

fn set(book: &mut Book, at: usize, block: usize, text: &str) -> Result<(), EpubError> {
    let chapter = chapter_id(book, at);
    book.apply(BookOp::SetText {
        chapter,
        block,
        text: text.to_owned(),
    })
    .map(|_| ())
}

/// The body of the chapter as saved; the rest of it must not have changed.
fn saved_body(fixture: &Fixture, book: &mut Book) -> String {
    assert_eq!(book.save(&[]).unwrap(), Saved::Written);
    let source = text_entry(&fixture.path, "OEBPS/ch.xhtml");
    assert!(source.starts_with(HEAD), "the head changed: {source}");
    assert!(source.ends_with(TAIL), "the end changed: {source}");
    source[HEAD.len()..source.len() - TAIL.len()].to_owned()
}

/// Opens `body`, checks that its first block reads `shown`, types `typed`
/// there, and expects `saved`.
fn check(body: &str, shown: &str, typed: &str, saved: &str) {
    let (fixture, mut book) = one(body);
    assert_eq!(blocks(&book, 0)[0].text, shown, "{body}");
    set(&mut book, 0, 0, typed).unwrap();
    assert_eq!(saved_body(&fixture, &mut book), saved, "{body}");
    assert_eq!(
        blocks(&open(&fixture.path), 0)[0].text,
        typed.replace('\u{1}', "")
    );
}

#[test]
fn markup_around_an_edit_stays() {
    check(
        "<p class=\"x\">See <a href=\"n.xhtml#1\">the <em>note</em></a> and <span dir=\"rtl\">שלום</span> here.</p>",
        "See the note and שלום here.",
        "See the note and שלום there.",
        "<p class=\"x\">See <a href=\"n.xhtml#1\">the <em>note</em></a> and <span dir=\"rtl\">שלום</span> there.</p>",
    );
}

#[test]
fn a_word_changed_inside_markup_stays_inside_it() {
    check(
        "<p>One <em>two</em> three</p>",
        "One two three",
        "One 222 three",
        "<p>One <em>222</em> three</p>",
    );
}

#[test]
fn a_picture_and_an_anchor_in_the_paragraph_stay() {
    check(
        "<p><a id=\"p1\"/>Before <img src=\"a.png\" alt=\"A\"/> after<!-- c --></p>",
        "Before after",
        "Before and after",
        "<p><a id=\"p1\"/>Before <img src=\"a.png\" alt=\"A\"/> and after<!-- c --></p>",
    );
}

#[test]
fn text_typed_after_a_link_or_a_note_reference_is_not_part_of_it() {
    check(
        "<p>Go <a href=\"x\">there</a></p>",
        "Go there",
        "Go there now",
        "<p>Go <a href=\"x\">there</a> now</p>",
    );
    check(
        "<p>Word<sup><a href=\"#n1\">1</a></sup></p>",
        "Word1",
        "Word1 more",
        "<p>Word<sup><a href=\"#n1\">1</a></sup> more</p>",
    );
    check(
        "<p><a href=\"x\">There</a> it is</p>",
        "There it is",
        "So There it is",
        "<p>So <a href=\"x\">There</a> it is</p>",
    );
}

#[test]
fn text_typed_after_emphasis_continues_it() {
    check(
        "<p><em>One</em></p>",
        "One",
        "One two",
        "<p><em>One two</em></p>",
    );
}

#[test]
fn removed_text_leaves_the_rest() {
    check(
        "<p>One <b>two</b> <i>three</i></p>",
        "One two three",
        "One three",
        "<p>One <b></b><i>three</i></p>",
    );
}

#[test]
fn a_word_typed_before_markup_that_starts_alike_stays_outside_it() {
    check(
        "<p>a <em>tb</em></p>",
        "a tb",
        "a tc tb",
        "<p>a tc <em>tb</em></p>",
    );
}

#[test]
fn source_line_wraps_and_entities_stay() {
    check(
        "<p>\n  Caf&eacute;&nbsp;&amp; bar\n  is&#160;op&shy;en.\n</p>",
        "Café & bar is open.",
        "Café & bar is open!",
        "<p>\n  Caf&eacute;&nbsp;&amp; bar\n  is&#160;op&shy;en!\n</p>",
    );
}

#[test]
fn line_breaks_show_as_new_lines_and_are_saved_as_breaks() {
    check(
        "<p>One<br/>\n  two</p>",
        "One\ntwo",
        "One\ntwo three",
        "<p>One<br/>\n  two three</p>",
    );
    check(
        "<p>One two</p>",
        "One two",
        "One\ntwo",
        "<p>One<br/>two</p>",
    );
    check(
        "<p>One <br/>\n  two</p>",
        "One\ntwo",
        "Onetwo",
        "<p>Onetwo</p>",
    );
}

#[test]
fn a_space_split_by_a_tag_is_one_space() {
    check(
        "<p>One <em> two</em></p>",
        "One two",
        "Onetwo",
        "<p>One<em>two</em></p>",
    );
    check(
        "<p>One <em> two</em></p>",
        "One two",
        "One xtwo",
        "<p>One <em> xtwo</em></p>",
    );
}

#[test]
fn typed_markup_characters_are_text() {
    check("<p>a</p>", "a", "a <b> & c", "<p>a &lt;b&gt; &amp; c</p>");
    check(
        "<p><![CDATA[a < b]]></p>",
        "a < b",
        "a < b & c",
        "<p><![CDATA[a < b]]> &amp; c<![CDATA[]]></p>",
    );
}

#[test]
fn characters_outside_the_basic_plane_stay_whole() {
    check(
        "<p>\u{1F600} &#x1F600;</p>",
        "\u{1F600} \u{1F600}",
        "\u{1F601} \u{1F600}",
        "<p>\u{1F601} &#x1F600;</p>",
    );
}

#[test]
fn a_control_character_is_not_written() {
    check("<p>a</p>", "a", "a\u{1}b", "<p>ab</p>");
}

#[test]
fn preformatted_text_keeps_its_spaces_and_lines() {
    check(
        "<pre>a  b\n c</pre>",
        "a  b\n c",
        "a   b\n\n c",
        "<pre>a   b\n\n c</pre>",
    );
}

#[test]
fn a_list_item_keeps_the_list_inside_it() {
    let (fixture, mut book) = one("<ul><li>Fruit<ul><li>Apple</li><li>Pear</li></ul></li></ul>");
    assert_eq!(texts(&blocks(&book, 0)), ["Fruit", "Apple", "Pear"]);
    set(&mut book, 0, 0, "Fruits").unwrap();
    set(&mut book, 0, 2, "Plum").unwrap();
    assert_eq!(
        saved_body(&fixture, &mut book),
        "<ul><li>Fruits<ul><li>Apple</li><li>Plum</li></ul></li></ul>"
    );
}

#[test]
fn a_paragraph_in_a_list_item_shows_once() {
    check(
        "<ul><li><p>One</p></li></ul>",
        "One",
        "One two",
        "<ul><li><p>One two</p></li></ul>",
    );
}

#[test]
fn an_untouched_paragraph_and_the_head_keep_their_source() {
    let rest = "<p  class='q' >A&#8212;b<br />c</p>\r\n<svg viewBox=\"0 0 1 1\"><path d=\"M0 0\"/></svg><a id=\"e\"/><div/>";
    check(
        &format!("<p>x</p>{rest}"),
        "x",
        "y",
        &format!("<p>y</p>{rest}"),
    );
}

#[test]
fn a_chapter_with_an_empty_title_element_is_read() {
    let mut all = entries(&[("ch.xhtml", "")]);
    all.last_mut().unwrap().1 =
        b"<html><head><title/></head><body><p>Text</p></body></html>".to_vec();
    let fixture = written(&all);
    assert_eq!(texts(&blocks(&open(&fixture.path), 0)), ["Text"]);
}

#[test]
fn a_long_chapter_is_edited_at_the_right_place() {
    let before: String = (1..=5000)
        .map(|i| format!("<p>Paragraph <em>{i}</em> &amp; é \u{1F600}</p>\r\n"))
        .collect();
    let (fixture, mut book) = one(&format!("{before}<p>Last <b>one</b></p>"));
    set(&mut book, 0, 5000, "Last 1ne").unwrap();
    assert_eq!(
        saved_body(&fixture, &mut book),
        format!("{before}<p>Last <b>1ne</b></p>")
    );
}

/// Random edits in a paragraph with every kind of markup: the save reads as
/// typed and drops no tag.
#[test]
fn any_edit_keeps_every_tag() {
    let paragraph =
        "<p>ab <a href=\"x\">ba<em> a</em></a>b&amp;a<br/> b<sup><a href=\"#n\">1</a></sup>\
         <span dir=\"rtl\"> ab&#160;</span><![CDATA[a<b]]> <img src=\"i\"/> ba<!-- ab --></p>";
    let (_fixture, mut book) = one(paragraph);
    let shown = blocks(&book, 0)[0].text.clone();
    let chars: Vec<char> = shown.chars().collect();
    let letters = ['a', 'b', ' ', '<', '&', '\n', '1', 'é'];
    // A linear congruential generator, so that each run types the same.
    let mut seed: u64 = 20_261_208;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    let tags = |s: &str| -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(at) = rest.find('<') {
            let end = rest[at..].find('>').unwrap() + at + 1;
            let tag = &rest[at..end];
            if !tag.starts_with("<br") && !tag.starts_with("<!") {
                out.push(tag.to_owned());
            }
            rest = &rest[end..];
        }
        out
    };
    let without_cdata = |s: &str| {
        let mut out = s.to_owned();
        while let Some(at) = out.find("<![CDATA[") {
            let end = out[at..].find("]]>").unwrap() + at + 3;
            out.replace_range(at..end, "");
        }
        out
    };
    let plain = |s: &str| -> String { s.chars().filter(|c| !c.is_whitespace()).collect() };
    for _ in 0..3000 {
        let mut text: Vec<char> = chars.clone();
        for _ in 0..1 + random(3) {
            let from = random(text.len() + 1);
            let to = from + random((text.len() - from).min(6) + 1);
            let typed: Vec<char> = (0..random(5))
                .map(|_| letters[random(letters.len())])
                .collect();
            text.splice(from..to, typed);
        }
        let text: String = text.into_iter().collect();
        set(&mut book, 0, 0, &text).unwrap_or_else(|e| panic!("no place for {text:?}: {e}"));
        let read = blocks(&book, 0);
        assert_eq!(plain(&read[0].text), plain(&text));
        let source = current_source(&book);
        let markup = source[HEAD.len()..source.len() - TAIL.len()].to_owned();
        assert_eq!(
            tags(&without_cdata(&markup)),
            tags(&without_cdata(paragraph)),
            "{text:?}"
        );
    }
}

/// The chapter as it would be saved now.
fn current_source(book: &Book) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.epub");
    let mut copy = book.clone();
    copy.save_copy(&path, false, &[]).unwrap();
    text_entry(&path, "OEBPS/ch.xhtml")
}

#[test]
fn a_chapter_keeps_its_encoding() {
    for (name, bom) in [
        ("UTF-8", "\u{FEFF}"),
        ("UTF-16LE", "\u{FEFF}"),
        ("UTF-16BE", "\u{FEFF}"),
        ("windows-1252", ""),
    ] {
        let declared = name.trim_end_matches("LE").trim_end_matches("BE");
        let source = |text: &str| {
            let s = format!("{bom}<?xml version=\"1.0\" encoding=\"{declared}\"?><html><body><p>{text}</p></body></html>");
            match name {
                "UTF-16LE" => s
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<u8>>(),
                "UTF-16BE" => s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
                "windows-1252" => s
                    .chars()
                    .map(|c| u8::try_from(u32::from(c)).unwrap())
                    .collect(),
                _ => s.into_bytes(),
            }
        };
        let mut all = entries(&[("ch.xhtml", "")]);
        all.last_mut().unwrap().1 = source("é one");
        let fixture = written(&all);
        let mut book = open(&fixture.path);
        assert_eq!(texts(&blocks(&book, 0)), ["é one"], "{name}");
        set(&mut book, 0, 0, "é two").unwrap();
        book.save(&[]).unwrap();
        assert_eq!(
            entry(&fixture.path, "OEBPS/ch.xhtml"),
            source("é two"),
            "{name}"
        );
    }
}

#[test]
fn a_letter_the_encoding_lacks_is_written_as_a_reference() {
    let head = "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><html><body><p>";
    let mut all = entries(&[("ch.xhtml", "")]);
    all.last_mut().unwrap().1 = format!("{head}a</p></body></html>").into_bytes();
    let fixture = written(&all);
    let mut book = open(&fixture.path);
    set(&mut book, 0, 0, "aש").unwrap();
    book.save(&[]).unwrap();
    assert_eq!(
        entry(&fixture.path, "OEBPS/ch.xhtml"),
        format!("{head}a&#x5e9;</p></body></html>").into_bytes()
    );
}

#[test]
fn a_chapter_whose_bytes_cannot_be_kept_is_not_edited() {
    let mut all = entries(&[("ch.xhtml", "")]);
    let bytes = [
        b"<html><body><p>a</p><p>".as_slice(),
        &[0xE9],
        b"</p></body></html>",
    ]
    .concat();
    all.last_mut().unwrap().1 = bytes;
    let fixture = written(&all);
    let before = std::fs::read(&fixture.path).unwrap();
    let mut book = open(&fixture.path);
    assert!(matches!(
        set(&mut book, 0, 0, "b"),
        Err(EpubError::Encoding { .. })
    ));
    assert!(!book.is_modified());
    book.save(&[]).unwrap();
    assert_eq!(std::fs::read(&fixture.path).unwrap(), before);
}

#[test]
fn a_second_save_keeps_the_first() {
    let (fixture, mut book) = one("<p>One</p><p>Two</p>");
    set(&mut book, 0, 0, "One more").unwrap();
    book.save(&[]).unwrap();
    assert!(!book.is_modified());
    assert_eq!(texts(&blocks(&book, 0)), ["One more", "Two"]);
    set(&mut book, 0, 1, "Two more").unwrap();
    assert!(book.is_modified());
    assert_eq!(
        saved_body(&fixture, &mut book),
        "<p>One more</p><p>Two more</p>"
    );
}

#[test]
fn going_back_to_the_opened_text_after_a_save_gives_the_opened_source() {
    let (fixture, mut book) = one("<p>One <em>two</em></p>");
    set(&mut book, 0, 0, "").unwrap();
    assert_eq!(texts(&blocks(&book, 0)), [""]);
    assert_eq!(saved_body(&fixture, &mut book), "<p><em></em></p>");
    set(&mut book, 0, 0, "One two").unwrap();
    assert!(book.is_modified());
    assert_eq!(saved_body(&fixture, &mut book), "<p>One <em>two</em></p>");
    assert!(!book.is_modified());
}

#[test]
fn replacing_back_to_the_original_clears_the_change() {
    let (_fixture, mut book) = one("<p>A cat.</p>");
    set(&mut book, 0, 0, "A owl.").unwrap();
    assert!(book.is_modified());
    set(&mut book, 0, 0, "A cat.").unwrap();
    assert!(!book.is_modified());
}

#[test]
fn undo_and_redo_give_back_the_bytes_and_typing_is_one_step() {
    let (fixture, mut book) = one("<p>One</p><p>Two</p>");
    let opened = std::fs::read(&fixture.path).unwrap();
    for text in ["One ", "One m", "One mo"] {
        set(&mut book, 0, 0, text).unwrap();
    }
    set(&mut book, 0, 1, "2").unwrap();
    assert!(book.undo().is_some());
    assert_eq!(texts(&blocks(&book, 0)), ["One mo", "Two"]);
    assert!(book.undo().is_some());
    assert_eq!(texts(&blocks(&book, 0)), ["One", "Two"]);
    assert!(!book.is_modified());
    assert!(book.undo().is_none());
    assert!(book.redo().is_some());
    assert_eq!(texts(&blocks(&book, 0)), ["One mo", "Two"]);
    book.undo().unwrap();
    book.save(&[]).unwrap();
    assert_eq!(std::fs::read(&fixture.path).unwrap(), opened);
}

/// mimetype stays first and stored, and the other entries as they were.
#[test]
fn an_edit_changes_only_its_characters() {
    let mut all = entries(&[
        ("ch.xhtml", "<p>Hello world.</p>"),
        ("b.xhtml", "<p>Other.</p>"),
    ]);
    all.push(("OEBPS/fonts/f.ttf".to_owned(), vec![7; 4000]));
    let fixture = written(&all);
    let mut book = open(&fixture.path);
    set(&mut book, 0, 0, "Hello, edited.").unwrap();
    book.save(&[]).unwrap();
    for (name, data) in &all {
        let now = entry(&fixture.path, name);
        if name == "OEBPS/ch.xhtml" {
            assert_eq!(now, xhtml("<p>Hello, edited.</p>").into_bytes());
        } else {
            assert_eq!(&now, data, "{name}");
        }
    }
    let file = std::fs::read(&fixture.path).unwrap();
    assert_eq!(&file[30..58], b"mimetypeapplication/epub+zip");
}

#[test]
fn a_signed_book_asks_before_its_signature_is_dropped() {
    let mut all = entries(&[("ch.xhtml", "<p>a</p>")]);
    all.push((
        "META-INF/signatures.xml".to_owned(),
        b"<signatures/>".to_vec(),
    ));
    let fixture = written(&all);
    let mut book = open(&fixture.path);
    set(&mut book, 0, 0, "b").unwrap();
    assert_eq!(
        book.save(&[]).unwrap(),
        Saved::Asks(vec![Question::RemovesSignature])
    );
    assert_eq!(
        book.save(&[Question::RemovesSignature]).unwrap(),
        Saved::Written
    );
    let archive = kernkraft_opc::Archive::from_bytes(
        std::fs::read(&fixture.path).unwrap(),
        &kernkraft_epub::Limits::default(),
    )
    .unwrap();
    assert!(!archive.contains("META-INF/signatures.xml"));
}

#[test]
fn a_save_refuses_a_file_changed_outside() {
    let (fixture, mut book) = one("<p>a</p>");
    set(&mut book, 0, 0, "b").unwrap();
    let other = archive_of(&entries(&[("ch.xhtml", "<p>theirs</p>")]));
    write_bytes(&fixture.path, &other);
    assert!(book.save(&[]).is_err());
    assert_eq!(std::fs::read(&fixture.path).unwrap(), other);
    let elsewhere = fixture.dir.path().join("mine.epub");
    std::fs::write(&elsewhere, b"x").unwrap();
    assert!(book.save_as(&elsewhere, false, &[]).is_err());
    assert_eq!(book.save_as(&elsewhere, true, &[]).unwrap(), Saved::Written);
    assert_eq!(texts(&blocks(&open(&elsewhere), 0)), ["b"]);
}
