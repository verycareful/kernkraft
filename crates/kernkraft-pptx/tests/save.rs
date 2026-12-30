// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Saving: only what changed is written, and nothing is lost on the way.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use common::{shape, Builder, Slide};
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    Deck, DeckKind, EditSession, Look, Op, OpenOptions, Question, RunStyle, Saved, SlideId,
    SlideOp, TextPosition, TextRange, TextTarget,
};

const FIRST: SlideId = SlideId(256);
const SECOND: SlideId = SlideId(257);
const ORIGIN: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin";

fn builder() -> Builder {
    let slide = |text| Slide::with(&shape(2, "<p:ph type=\"title\"/>", "", text));
    let mut builder = Builder::new(vec![slide("one"), slide("two")]);
    builder.parts = vec![("custom/unknown.bin".to_owned(), b"kept".to_vec())];
    builder
}

fn open(path: &Path) -> EditSession {
    EditSession::new(Deck::open(path, &OpenOptions::default(), &NoProgress).unwrap())
}

fn parts(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    (0..zip.len())
        .map(|at| {
            let mut entry = zip.by_index(at).unwrap();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            (entry.name().unwrap().into_owned(), data)
        })
        .collect()
}

fn differing(a: &BTreeMap<String, Vec<u8>>, b: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    a.keys()
        .chain(b.keys().filter(|k| !a.contains_key(*k)))
        .filter(|&k| a.get(k) != b.get(k))
        .cloned()
        .collect()
}

fn typing(edit: &mut EditSession, text: &str) {
    let target = TextTarget {
        slide: FIRST,
        shape: 2,
        cell: None,
    };
    let at = TextPosition {
        paragraph: 0,
        offset: 0,
    };
    edit.apply(Op::InsertText {
        range: TextRange::caret(target, at),
        text: text.to_owned(),
        style: RunStyle::default(),
    })
    .unwrap();
}

fn slides(edit: &mut EditSession, op: SlideOp) {
    edit.apply(Op::Slides(op)).unwrap();
}

fn saved(edit: &mut EditSession) {
    assert_eq!(edit.save(&[]).unwrap(), Saved::Written);
}

#[test]
fn save_unchanged_keeps_every_part_identical() {
    let path = builder().file();
    let before = parts(&path);
    saved(&mut open(&path));
    assert_eq!(differing(&before, &parts(&path)), [""; 0]);
}

#[test]
fn one_word_changed_touches_one_part() {
    let path = builder().file();
    let before = parts(&path);
    let mut edit = open(&path);
    typing(&mut edit, "new ");
    assert!(edit.is_modified());
    saved(&mut edit);
    assert!(!edit.is_modified());
    assert_eq!(differing(&before, &parts(&path)), ["ppt/slides/slide1.xml"]);
    // A second save finds the file as this session left it.
    typing(&mut edit, "very ");
    saved(&mut edit);
    edit.undo().unwrap();
    assert!(edit.is_modified());
}

#[test]
fn save_refuses_a_file_changed_outside() {
    let path = builder().file();
    let mut edit = open(&path);
    typing(&mut edit, "new ");
    fs::write(&path, b"another program's").unwrap();
    assert!(edit.save(&[]).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"another program's");
    assert!(edit.is_modified());
}

#[test]
fn undo_to_the_start_saves_identical_parts() {
    let path = builder().file();
    let before = parts(&path);
    let mut edit = open(&path);
    let layout = edit.deck().layouts().unwrap()[0].id.clone();
    typing(&mut edit, "new ");
    slides(&mut edit, SlideOp::Add { at: 2, layout });
    slides(
        &mut edit,
        SlideOp::Duplicate {
            slides: vec![FIRST],
        },
    );
    slides(
        &mut edit,
        SlideOp::SetNotes {
            slide: FIRST,
            text: "say".to_owned(),
        },
    );
    let data = edit.copy_slides(&[FIRST]).unwrap();
    let look = Look::Source;
    slides(&mut edit, SlideOp::Paste { at: 0, data, look });
    slides(
        &mut edit,
        SlideOp::Delete {
            slides: vec![SECOND],
        },
    );
    slides(
        &mut edit,
        SlideOp::SetSection {
            at: FIRST,
            name: Some("s".to_owned()),
        },
    );
    saved(&mut edit);
    while edit.undo().is_some() {}
    saved(&mut edit);
    assert_eq!(differing(&before, &parts(&path)), [""; 0]);
}

#[test]
fn deleting_a_slide_removes_only_parts_nothing_else_uses() {
    let mut builder = builder();
    let picture = |target: &str| ("rId7".to_owned(), "image".to_owned(), target.to_owned());
    builder.slides[0].rels = vec![picture("../media/shared.png")];
    builder.slides[1].rels = vec![
        picture("../media/shared.png"),
        (
            "rId8".to_owned(),
            "image".to_owned(),
            "../media/own.png".to_owned(),
        ),
    ];
    builder
        .parts
        .push(("ppt/media/shared.png".to_owned(), b"s".to_vec()));
    builder
        .parts
        .push(("ppt/media/own.png".to_owned(), b"o".to_vec()));
    let path = builder.file();
    let mut edit = open(&path);
    slides(
        &mut edit,
        SlideOp::Delete {
            slides: vec![SECOND],
        },
    );
    saved(&mut edit);
    let names: Vec<String> = parts(&path).into_keys().collect();
    let has = |name: &str| names.iter().any(|n| n == name);
    assert!(
        has("ppt/media/shared.png") && has("custom/unknown.bin"),
        "{names:?}"
    );
    assert!(
        !has("ppt/media/own.png") && !has("ppt/slides/slide2.xml"),
        "{names:?}"
    );
    assert!(!has("ppt/slides/_rels/slide2.xml.rels"), "{names:?}");
}

/// The package's own relationships, with one that says the file is signed.
fn signed(path: &Path) -> PathBuf {
    let out = path.with_extension("signed.pptx");
    let mut held = parts(path);
    let rels = String::from_utf8(held["_rels/.rels"].clone()).unwrap();
    let rels = rels.replace(
        "</Relationships>",
        &format!("<Relationship Id=\"rId9\" Type=\"{ORIGIN}\" Target=\"_xmlsignatures/origin.sigs\"/></Relationships>"),
    );
    held.insert("_rels/.rels".to_owned(), rels.into_bytes());
    held.insert("_xmlsignatures/origin.sigs".to_owned(), Vec::new());
    let mut zip = zip::ZipWriter::new(fs::File::create(&out).unwrap());
    for (name, data) in held {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut zip, &data).unwrap();
    }
    zip.finish().unwrap();
    out
}

#[test]
fn a_changed_signed_deck_asks_first_and_then_loses_the_signature() {
    let path = signed(&builder().file());
    let mut edit = open(&path);
    typing(&mut edit, "new ");
    let before = parts(&path);
    assert_eq!(
        edit.save(&[]).unwrap(),
        Saved::Asks(vec![Question::RemovesSignature])
    );
    assert_eq!(differing(&before, &parts(&path)), [""; 0]);
    assert_eq!(
        edit.save(&[Question::RemovesSignature]).unwrap(),
        Saved::Written
    );
    assert!(!parts(&path).contains_key("_xmlsignatures/origin.sigs"));
    // Answered once for this file.
    typing(&mut edit, "very ");
    saved(&mut edit);
}

#[test]
fn a_kind_without_macros_asks_before_it_drops_them() {
    let mut builder = builder();
    builder.slides[0].rels = Vec::new();
    let path = builder.file();
    let mut edit = open(&path);
    let macros = path.with_extension("pptm");
    assert_eq!(
        edit.save_as(&macros, DeckKind::Pptm, false, &[]).unwrap(),
        Saved::Written
    );
    let types = String::from_utf8(parts(&macros)["[Content_Types].xml"].clone()).unwrap();
    assert!(
        types.contains("presentation.macroEnabled.main+xml"),
        "{types}"
    );
    // The session's file is the new one.
    typing(&mut edit, "new ");
    let original = parts(&path);
    saved(&mut edit);
    assert_eq!(differing(&original, &parts(&path)), [""; 0]);
    // A file in the way is kept unless replacing was chosen.
    assert!(edit.save_copy(&path, false, &[]).is_err());
    assert_eq!(edit.save_copy(&path, true, &[]).unwrap(), Saved::Written);
    assert_eq!(DeckKind::of(Path::new("a.PPSM")), Some(DeckKind::Ppsm));
}

#[test]
fn macros_are_dropped_only_when_accepted() {
    let mut builder = builder();
    builder.presentation_rels = vec![(
        "rId50".to_owned(),
        "vbaProject".to_owned(),
        "vbaProject.bin".to_owned(),
    )];
    builder
        .parts
        .push(("ppt/vbaProject.bin".to_owned(), b"vba".to_vec()));
    let path = builder.file();
    let mut edit = open(&path);
    let plain = path.with_extension("copy.pptx");
    assert_eq!(
        edit.save_copy(&plain, false, &[]).unwrap(),
        Saved::Asks(vec![Question::DropsMacros])
    );
    assert!(!plain.exists());
    assert_eq!(
        edit.save_copy(&plain, false, &[Question::DropsMacros])
            .unwrap(),
        Saved::Written
    );
    assert!(!parts(&plain).contains_key("ppt/vbaProject.bin"));
}

#[test]
fn shows_and_templates_are_saved_as_their_kinds() {
    let mut builder = builder();
    builder.slides[0].rels = Vec::new();
    let path = builder.file();
    let mut edit = open(&path);
    for (kind, ending, main) in [
        (DeckKind::Ppsx, "ppsx", "presentationml.slideshow.main+xml"),
        (
            DeckKind::Ppsm,
            "ppsm",
            "powerpoint.slideshow.macroEnabled.main+xml",
        ),
        (DeckKind::Potx, "potx", "presentationml.template.main+xml"),
        (
            DeckKind::Potm,
            "potm",
            "powerpoint.template.macroEnabled.main+xml",
        ),
        (
            DeckKind::Pptx,
            "pptx",
            "presentationml.presentation.main+xml",
        ),
    ] {
        // Beside the deck under its own name, which no other run shares.
        let stem = path.file_stem().unwrap().to_string_lossy();
        let saved = path.with_file_name(format!("{stem}-kind.{ending}"));
        assert_eq!(
            edit.save_as(&saved, kind, false, &[]).unwrap(),
            Saved::Written
        );
        let types = String::from_utf8(parts(&saved)["[Content_Types].xml"].clone()).unwrap();
        assert!(types.contains(main), "{ending}: {types}");
        let again = open(&saved);
        assert_eq!(again.deck().slides().len(), 2, "{ending}");
    }
}
