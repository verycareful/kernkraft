// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Presentations in the old binary format, opened through the engine.

#![allow(clippy::unwrap_used)]

#[path = "../../kernkraft-ppt/tests/common/mod.rs"]
mod old;

use std::fs;
use std::path::PathBuf;

use kernkraft_opc::cfb::{self, Item};
use kernkraft_slides_engine::{Engine, Memory, OpenRequest, SaveRequest, SlideRequest};
use old::{
    document, macro_info, main_master, presentation, shape, slide, storage, text_chars,
    text_header, Made, Parts, ShapeSpec, DOCUMENT, MASTER,
};
use serde_json::{json, Value};

fn engine() -> Engine {
    Engine::new(PathBuf::from("/dev/null/painter"), Memory::default())
}

fn open(path: PathBuf) -> OpenRequest {
    OpenRequest {
        path,
        job: None,
        date_format: None,
        password: None,
    }
}

fn save(handle: i64, path: Option<PathBuf>) -> SaveRequest {
    SaveRequest {
        handle,
        path,
        copy: false,
        replace: true,
        accepted: Vec::new(),
    }
}

/// A presentation of one slide with a WordArt shape, which a deck keeps only
/// as plain text, in a file named `name`.
fn file(name: &str) -> (tempfile::TempDir, PathBuf) {
    let word_art = shape(&ShapeSpec {
        kind: 1,
        id: 2049,
        flags: 0xA00,
        anchor: Some([576, 576, 1728, 2880]),
        complex: vec![(0x00C0, old::utf16("Wavy"))],
        textbox: vec![text_header(4), text_chars("Wavy")],
        ..ShapeSpec::default()
    });
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    fs::write(&path, presentation(vec![slide(&[word_art], &[])]).bytes()).unwrap();
    (folder, path)
}

#[test]
fn an_old_presentation_opens_and_says_what_it_left_out() {
    let engine = engine();
    let (_folder, path) = file("lecture.ppt");
    let fields = Value::Object(engine.open(open(path)).unwrap());
    assert_eq!(fields["converted"], true);
    assert_eq!(
        fields["notCarried"],
        json!([{ "slide": 256, "what": "WordArt, kept as plain text" }])
    );
    let handle = fields["handle"].as_i64().unwrap();
    let slide = engine.slide(SlideRequest { handle, slide: 256 }).unwrap();
    assert_eq!(slide["notes"], "");
}

#[test]
fn the_old_presentation_is_never_written() {
    let engine = engine();
    // Named as a new deck, so that only where it came from protects it.
    let (folder, path) = file("lecture.pptx");
    let before = fs::read(&path).unwrap();
    let handle = engine.open(open(path.clone())).unwrap()["handle"]
        .as_i64()
        .unwrap();
    assert!(engine.save(save(handle, None)).is_err());
    let linked = folder.path().join("linked.pptx");
    std::os::unix::fs::symlink(&path, &linked).unwrap();
    for target in [path.clone(), linked] {
        let refused = engine.save(save(handle, Some(target))).unwrap_err();
        assert_eq!(refused.kind, "Unsupported", "{}", refused.message);
    }
    assert_eq!(fs::read(&path).unwrap(), before);
    // A new file is written, and saved to from then on.
    let new = folder.path().join("converted.pptx");
    assert_eq!(engine.save(save(handle, Some(new))).unwrap()["saved"], true);
    assert_eq!(engine.save(save(handle, None)).unwrap()["saved"], true);
}

/// The persist id of the macro project.
const PROJECT: u32 = 9;

#[test]
fn an_old_presentation_says_whether_it_holds_macros() {
    let engine = engine();
    let (_folder, plain) = file("lecture.ppt");
    assert_eq!(engine.open(open(plain)).unwrap()["macros"], false);

    let mut parts = Parts::default();
    parts.slides.push((3, 256, Vec::new()));
    parts.extra.push(macro_info(PROJECT));
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(3, slide(&[], &[]));
    made.add(PROJECT, storage(b"a macro project"));
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("quiz.ppt");
    fs::write(&path, made.bytes()).unwrap();
    assert_eq!(engine.open(open(path)).unwrap()["macros"], true);
}

#[test]
fn another_old_office_file_is_still_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("letter.doc");
    let other = [Item::Stream {
        name: "WordDocument".to_owned(),
        data: vec![0; 16],
    }];
    fs::write(&path, cfb::write(&other).unwrap()).unwrap();
    let refused = engine().open(open(path)).unwrap_err();
    assert_eq!(refused.kind, "Package", "{}", refused.message);
}
