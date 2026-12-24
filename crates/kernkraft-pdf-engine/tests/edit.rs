// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The box of an `editText` request: `left` and `width`, fractions of the
//! displayed page's width, as `addText`'s `at` and `width` are; and the
//! refusal of a family that was named and cannot show the text.

use std::path::{Path, PathBuf};

use kernkraft_pdf::doc::OpenOptions;
use kernkraft_pdf::file::ReadLimits;
use kernkraft_pdf_engine::edit::{ApplyRequest, Op};
use kernkraft_pdf_engine::fonts::FontsRequest;
use kernkraft_pdf_engine::open::Source;
use kernkraft_pdf_engine::read::TextRequest;
use kernkraft_pdf_engine::Engine;
use serde_json::{json, Value};

#[path = "../../kernkraft-font/tests/common/mod.rs"]
mod fontkit;

const OPTIONS: OpenOptions = OpenOptions {
    limits: ReadLimits {
        max_object_elements: 1 << 20,
        max_xref_entries: 1 << 24,
        max_object_stream_bytes: 1 << 26,
    },
    cached_objects: 64,
    cached_object_streams: 4,
    max_diagnostics: 100,
    memory_open_limit: 0,
};

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf")
}

fn open(engine: &Engine) -> i64 {
    let source = Source {
        path: sample(),
        password: String::new(),
    };
    engine.open(source).unwrap()["handle"].as_i64().unwrap()
}

fn read(engine: &Engine, handle: i64) -> Value {
    Value::Object(
        engine
            .text(TextRequest {
                handle,
                page: 1,
                job: None,
            })
            .unwrap(),
    )
}

/// The block of the sample's heading and the revision it was read at.
fn heading(engine: &Engine, handle: i64) -> (u64, u64) {
    let text = read(engine, handle);
    let line = text["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["text"] == "Kern -- Project Architecture Brief")
        .unwrap();
    (
        line["block"].as_u64().unwrap(),
        text["revision"].as_u64().unwrap(),
    )
}

fn request(handle: i64, block: u64, revision: u64, text: &str, extra: Value) -> ApplyRequest {
    let mut op = json!({
        "op": "editText", "page": 1, "block": block, "revision": revision, "text": text
    });
    op.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    serde_json::from_value(json!({ "handle": handle, "op": op })).unwrap()
}

#[test]
fn the_op_takes_a_left_and_a_width() {
    let parsed: ApplyRequest = serde_json::from_str(
        r#"{"handle":1,"op":{"op":"editText","page":1,"block":3,"revision":12,
            "text":"x","left":0.1,"width":0.5}}"#,
    )
    .unwrap();
    let Op::EditText { left, width, .. } = parsed.op else {
        panic!("not an editText");
    };
    assert_eq!((left, width), (Some(0.1), Some(0.5)));
}

#[test]
fn a_request_without_them_leaves_both_unset() {
    let parsed: ApplyRequest = serde_json::from_str(
        r#"{"handle":1,"op":{"op":"editText","page":1,"block":3,"revision":12,"text":"x"}}"#,
    )
    .unwrap();
    let Op::EditText { left, width, .. } = parsed.op else {
        panic!("not an editText");
    };
    assert_eq!((left, width), (None, None));
}

#[test]
fn a_field_the_op_does_not_have_is_refused() {
    for field in [r#""right":0.9"#, r#""top":0.1"#, r#""left":"far""#] {
        let text = format!(
            r#"{{"handle":1,"op":{{"op":"editText","page":1,"block":3,"revision":12,
                "text":"x",{field}}}}}"#
        );
        assert!(
            serde_json::from_str::<ApplyRequest>(&text).is_err(),
            "{field}"
        );
    }
}

#[test]
fn a_width_changes_how_many_lines_the_text_takes() {
    // Three two-letter words: all fit a line 0.95 of the page across, and a
    // line 0.01 across holds no more than one of them.
    let engine = Engine::new(OPTIONS);
    let handle = open(&engine);
    let (block, revision) = heading(&engine, handle);
    let wide = engine
        .apply(request(
            handle,
            block,
            revision,
            "ab cd ef",
            json!({ "width": 0.95 }),
        ))
        .unwrap();
    assert_eq!(wide["lines"], 1);
    engine
        .undo(kernkraft_pdf_engine::HandleRequest { handle })
        .unwrap();
    let (block, revision) = heading(&engine, handle);
    let narrow = engine
        .apply(request(
            handle,
            block,
            revision,
            "ab cd ef",
            json!({ "width": 0.01 }),
        ))
        .unwrap();
    assert!(narrow["lines"].as_u64().unwrap() >= 3, "{narrow:?}");
}

#[test]
fn a_left_puts_the_blocks_left_edge_there() {
    let engine = Engine::new(OPTIONS);
    let handle = open(&engine);
    let (block, revision) = heading(&engine, handle);
    engine
        .apply(request(
            handle,
            block,
            revision,
            "Kern Brief",
            json!({ "left": 0.5 }),
        ))
        .unwrap();
    let text = read(&engine, handle);
    let moved = text["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["text"] == "Kern Brief")
        .expect("the edited line is read back")["block"]
        .as_u64()
        .unwrap();
    let rect = &text["blocks"][moved as usize]["rect"];
    assert!((rect[0].as_f64().unwrap() - 0.5).abs() < 1e-6, "{rect}");
}

#[test]
fn a_box_that_is_not_on_the_page_is_refused_as_invalid() {
    let engine = Engine::new(OPTIONS);
    let handle = open(&engine);
    let (block, revision) = heading(&engine, handle);
    for extra in [
        json!({ "width": 0.0 }),
        json!({ "width": -0.5 }),
        json!({ "left": 1.5 }),
        json!({ "left": -2.0, "width": 1.0 }),
    ] {
        let refused = engine
            .apply(request(handle, block, revision, "X", extra.clone()))
            .unwrap_err();
        assert_eq!(refused.kind, "Invalid", "{extra}");
    }
    // Nothing was changed: the heading is still there to be read.
    assert_eq!(heading(&engine, handle), (block, revision));
}

#[test]
fn an_empty_text_ignores_the_box() {
    let engine = Engine::new(OPTIONS);
    let handle = open(&engine);
    let (block, revision) = heading(&engine, handle);
    let done = engine
        .apply(request(
            handle,
            block,
            revision,
            "",
            json!({ "left": 7.0, "width": -1.0 }),
        ))
        .unwrap();
    assert_eq!(done["lines"], 0);
}

/// A face of `family` with a square glyph for each of `chars`, written to
/// `dir`.
fn face_file(dir: &Path, file: &str, family: &'static str, chars: &[char]) -> PathBuf {
    use fontkit::sfnt::{self, Glyph, SfntSpec};
    let square = vec![vec![
        (0, 0, true),
        (500, 0, true),
        (500, 500, true),
        (0, 500, true),
    ]];
    let mut glyphs = vec![Glyph {
        name: ".notdef",
        advance: 500,
        contours: vec![],
    }];
    let mut unicode: Vec<(u16, u16)> = Vec::new();
    for c in chars {
        unicode.push((
            u16::try_from(u32::from(*c)).unwrap(),
            u16::try_from(glyphs.len()).unwrap(),
        ));
        glyphs.push(Glyph {
            name: "glyph",
            advance: 600,
            contours: square.clone(),
        });
    }
    unicode.sort_unstable();
    let mut spec = SfntSpec::new(glyphs);
    spec.unicode = unicode;
    spec.family = family;
    spec.full = family;
    spec.postscript = family;
    let path = dir.join(file);
    std::fs::write(&path, sfnt::build(&spec)).unwrap();
    path
}

/// An engine with a Latin-only family and a Japanese face in its font list.
fn engine_with_fonts(dir: &Path) -> Engine {
    let engine = Engine::new(OPTIONS);
    let paths = vec![
        face_file(dir, "a-latin.ttf", "Latin Only", &['K', 'e', 'r', 'n']),
        face_file(dir, "b-cjk.ttf", "Japanese Sans", &['\u{65E5}', '\u{672C}']),
    ];
    engine
        .set_system_fonts(FontsRequest { paths, job: None })
        .unwrap();
    engine
}

#[test]
fn a_named_family_that_lacks_a_character_reaches_the_wire_by_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine_with_fonts(dir.path());
    let handle = open(&engine);
    let (block, revision) = heading(&engine, handle);
    let refused = engine
        .apply(request(
            handle,
            block,
            revision,
            "\u{65E5}\u{672C}",
            json!({ "family": "Latin Only" }),
        ))
        .unwrap_err();
    assert_eq!(refused.kind, "FamilyLacksCharacter");
    assert!(
        refused.message.contains("Latin Only"),
        "{}",
        refused.message
    );
    assert!(refused.message.contains("U+65E5"), "{}", refused.message);
    // Nothing was changed: the heading is still there to be read.
    assert_eq!(heading(&engine, handle), (block, revision));

    let added: ApplyRequest = serde_json::from_value(json!({
        "handle": handle,
        "op": { "op": "addText", "page": 1, "at": [0.2, 0.2], "width": 0.5,
                "text": "\u{65E5}\u{672C}", "family": "Latin Only", "size": 12.0 }
    }))
    .unwrap();
    let refused = engine.apply(added).unwrap_err();
    assert_eq!(refused.kind, "FamilyLacksCharacter");
    assert!(refused.message.contains("U+65E5"), "{}", refused.message);
}

#[test]
fn a_named_family_the_list_does_not_have_reaches_the_wire_without_a_character() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine_with_fonts(dir.path());
    let handle = open(&engine);
    let (block, revision) = heading(&engine, handle);
    let refused = engine
        .apply(request(
            handle,
            block,
            revision,
            "Kern",
            json!({ "family": "Absent Sans" }),
        ))
        .unwrap_err();
    assert_eq!(refused.kind, "FamilyLacksCharacter");
    assert!(
        refused.message.contains("Absent Sans"),
        "{}",
        refused.message
    );
    assert!(!refused.message.contains("U+"), "{}", refused.message);
}

/// The block's replacement and an added text of two Han characters take the
/// face of the `language` the request gives.
#[test]
fn the_language_of_new_text_reaches_the_library_from_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let han = ['\u{65E5}', '\u{672C}'];
    let engine = Engine::new(OPTIONS);
    let paths = vec![
        face_file(dir.path(), "a-jp.ttf", "Test CJK JP", &han),
        face_file(dir.path(), "b-sc.ttf", "Test CJK SC", &han),
    ];
    engine
        .set_system_fonts(FontsRequest { paths, job: None })
        .unwrap();
    let handle = open(&engine);
    let added: ApplyRequest = serde_json::from_value(json!({
        "handle": handle,
        "op": { "op": "addText", "page": 1, "at": [0.2, 0.2], "width": 0.5,
                "text": "\u{65E5}\u{672C}", "size": 12.0, "language": "zh-Hans" }
    }))
    .unwrap();
    let added = engine.apply(added).unwrap();
    assert_eq!(added["family"], "Test CJK SC");

    let (block, revision) = heading(&engine, handle);
    let edited = engine
        .apply(request(
            handle,
            block,
            revision,
            "\u{65E5}\u{672C}",
            json!({ "language": "zh-CN" }),
        ))
        .unwrap();
    let notes = edited["notes"].to_string();
    assert!(notes.contains("Test CJK SC"), "{notes}");
}

#[test]
fn blank_pages_are_put_in_and_taken_out_again_by_undo() {
    let engine = Engine::new(OPTIONS);
    let handle = open(&engine);
    let request = |op: Value| -> ApplyRequest {
        serde_json::from_value(json!({ "handle": handle, "op": op })).unwrap()
    };
    let answer = engine
        .apply(request(
            json!({ "op": "insertBlankPages", "at": 1, "count": 2 }),
        ))
        .unwrap();
    let pages = answer["pages"].as_u64().unwrap();
    let back = engine
        .undo(kernkraft_pdf_engine::HandleRequest { handle })
        .unwrap();
    assert_eq!(back["pages"].as_u64().unwrap() + 2, pages);
}
