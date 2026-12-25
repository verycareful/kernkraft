// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Equations inserted, changed and saved.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use common::{xfrm, Builder, Slide};
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    Deck, EditSession, Op, OpenOptions, Saved, SlideId, TextPosition, TextRange, TextTarget,
};

const OBJECT: &str = "\u{fffc}";

fn target() -> TextTarget {
    TextTarget {
        slide: SlideId(256),
        shape: 2,
        cell: None,
    }
}

fn at(offset: usize) -> TextPosition {
    TextPosition {
        paragraph: 0,
        offset,
    }
}

fn builder() -> Builder {
    let shape = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Box\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr>\
         <p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
         <p:txBody><a:bodyPr wrap=\"square\"/><a:lstStyle/>\
         <a:p><a:r><a:rPr sz=\"2800\"/><a:t>ab</a:t></a:r></a:p></p:txBody></p:sp>",
        xfrm(50, 50, 400, 100)
    );
    Builder::new(vec![Slide::with(&shape)])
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

fn text(edit: &EditSession) -> String {
    edit.paragraphs(target()).unwrap().join("\n")
}

fn typed(edit: &EditSession) -> Option<(String, bool)> {
    edit.equation(target(), at(1)).unwrap()
}

#[test]
fn an_equation_is_inserted_changed_and_deleted_as_one_character() {
    let mut edit = EditSession::new(builder().open());
    let changed = edit
        .apply(Op::InsertEquation {
            target: target(),
            at: at(1),
            linear: "x^2/2".to_owned(),
            display: false,
        })
        .unwrap();
    assert_eq!(changed.caret, Some((target(), at(4))));
    assert_eq!(text(&edit), format!("a{OBJECT}b"));
    assert_eq!(typed(&edit), Some(("(x^2)/2".to_owned(), false)));
    edit.apply(Op::SetEquation {
        target: target(),
        at: at(1),
        linear: "x^2/3".to_owned(),
        display: true,
    })
    .unwrap();
    assert_eq!(typed(&edit), Some(("(x^2)/3".to_owned(), true)));
    assert_eq!(text(&edit), format!("a{OBJECT}b"));
    edit.apply(Op::DeleteText {
        range: TextRange {
            target: target(),
            from: at(1),
            to: at(4),
        },
    })
    .unwrap();
    assert_eq!(text(&edit), "ab");
    edit.undo().unwrap();
    assert_eq!(typed(&edit), Some(("(x^2)/3".to_owned(), true)));
}

#[test]
fn a_saved_equation_has_a_picture_for_those_who_cannot_read_it() {
    let path = builder().file();
    let mut edit = open(&path);
    edit.apply(Op::InsertEquation {
        target: target(),
        at: at(1),
        linear: "a/b".to_owned(),
        display: false,
    })
    .unwrap();
    assert_eq!(edit.save(&[]).unwrap(), Saved::Written);
    let saved = parts(&path);
    let slide = String::from_utf8(saved["ppt/slides/slide1.xml"].clone()).unwrap();
    assert!(slide.contains("Requires=\"a14\""), "{slide}");
    assert!(slide.contains("Fallback"), "{slide}");
    let picture = saved
        .iter()
        .find(|(name, _)| name.starts_with("ppt/media/"))
        .unwrap();
    let picture = image::load_from_memory(picture.1).unwrap().into_rgba8();
    assert_eq!((picture.width(), picture.height()), (1200, 300));
    assert!(picture.pixels().any(|p| p.0[3] > 0), "the text is painted");

    // Read again, the shape is edited as any other, and a second save keeps
    // one picture.
    let mut edit = open(&path);
    assert_eq!(text(&edit), format!("a{OBJECT}b"));
    assert_eq!(typed(&edit), Some(("a/b".to_owned(), false)));
    edit.apply(Op::SetEquation {
        target: target(),
        at: at(1),
        linear: "a/c".to_owned(),
        display: false,
    })
    .unwrap();
    assert_eq!(edit.save(&[]).unwrap(), Saved::Written);
    let again = parts(&path);
    let pictures = again.keys().filter(|n| n.starts_with("ppt/media/")).count();
    assert_eq!(pictures, 1);
    let slide = String::from_utf8(again["ppt/slides/slide1.xml"].clone()).unwrap();
    assert_eq!(slide.matches("AlternateContent").count(), 2, "{slide}");
    assert_eq!(typed(&open(&path)), Some(("a/c".to_owned(), false)));
}

#[test]
fn a_turned_shape_keeps_an_upright_picture_of_itself() {
    let shape = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Box\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr>\
         <p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
         <p:txBody><a:bodyPr wrap=\"square\"/><a:lstStyle/><a:p/></p:txBody></p:sp>",
        xfrm(100, 100, 400, 100).replace("<a:xfrm>", "<a:xfrm rot=\"5400000\">")
    );
    let path = Builder::new(vec![Slide::with(&shape)]).file();
    let mut edit = open(&path);
    edit.apply(Op::InsertEquation {
        target: target(),
        at: at(0),
        linear: "a/b".to_owned(),
        display: false,
    })
    .unwrap();
    assert_eq!(edit.save(&[]).unwrap(), Saved::Written);
    let saved = parts(&path);
    let picture = saved
        .iter()
        .find(|(name, _)| name.starts_with("ppt/media/"))
        .unwrap();
    let picture = image::load_from_memory(picture.1).unwrap();
    assert_eq!((picture.width(), picture.height()), (300, 1200));
    // The text stands at the start of its line, which a quarter turn takes to
    // the top of the picture.
    let picture = picture.to_rgba8();
    let top = picture
        .enumerate_pixels()
        .filter(|(_, _, p)| p[3] > 0)
        .map(|(_, y, _)| y)
        .min()
        .unwrap();
    assert!(top < 150, "the first painted row is {top}");
    let slide = String::from_utf8(saved["ppt/slides/slide1.xml"].clone()).unwrap();
    let fallback = &slide[slide.find("Fallback").unwrap()..];
    assert!(fallback.contains("<a:xfrm rot=\"0\">"), "{fallback}");
}
