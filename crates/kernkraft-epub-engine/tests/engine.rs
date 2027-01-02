// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The requests an adapter sends, as JSON, and what comes back. Places in
//! text count UTF-16 code units, as Java and JavaScript strings do.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use kernkraft_epub_engine::Engine;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

fn request<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

/// A new book and its handle, and the id of its one chapter.
fn book(engine: &Engine, dir: &Path) -> (i64, String) {
    let made = engine
        .create(request(json!({
            "path": dir.join("b.epub"),
            "title": "T",
            "author": "A",
            "language": "en",
            "chapterTitle": "One",
        })))
        .unwrap();
    let handle = made["handle"].as_i64().unwrap();
    let chapter = made["chapters"][0]["id"].as_str().unwrap().to_owned();
    (handle, chapter)
}

fn blocks(engine: &Engine, handle: i64, chapter: &str) -> Vec<Value> {
    let answer = engine
        .blocks(request(json!({ "handle": handle, "chapter": chapter })))
        .unwrap();
    answer["blocks"].as_array().unwrap().clone()
}

fn edit(engine: &Engine, handle: i64, op: Value) -> serde_json::Map<String, Value> {
    engine
        .edit(request(json!({ "handle": handle, "op": op })))
        .unwrap()
}

/// The block that holds text, the last of a new chapter.
fn body(engine: &Engine, handle: i64, chapter: &str) -> usize {
    blocks(engine, handle, chapter).len() - 1
}

#[test]
fn a_book_is_made_typed_in_split_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new();
    let (handle, chapter) = book(&engine, dir.path());
    let at = body(&engine, handle, &chapter);
    let typed = edit(
        &engine,
        handle,
        json!({ "type": "setText", "chapter": chapter, "block": at, "text": "😀 one two" }),
    );
    assert_eq!(typed["chapters"], json!([chapter]));
    assert_eq!(typed["canUndo"], json!(true));
    assert_eq!(typed["modified"], json!(true));
    // The smiley is two code units: the space after "one" is unit 6.
    let split = edit(
        &engine,
        handle,
        json!({ "type": "split", "chapter": chapter, "block": at, "at": 6 }),
    );
    assert_eq!(split["caret"], json!({ "block": at + 1, "offset": 0 }));
    let shown = blocks(&engine, handle, &chapter);
    assert_eq!(shown[at]["text"], "😀 one");
    assert_eq!(shown[at + 1]["text"], "two");
    let saved = engine.save(request(json!({ "handle": handle }))).unwrap();
    assert_eq!(saved["saved"], json!(true));
    assert_eq!(saved["modified"], json!(false));
}

#[test]
fn a_join_answers_the_caret_in_code_units() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new();
    let (handle, chapter) = book(&engine, dir.path());
    let at = body(&engine, handle, &chapter);
    let set = |block: usize, text: &str| {
        edit(
            &engine,
            handle,
            json!({ "type": "setText", "chapter": chapter, "block": block, "text": text }),
        );
    };
    set(at, "😀😀");
    edit(
        &engine,
        handle,
        json!({ "type": "split", "chapter": chapter, "block": at, "at": 4 }),
    );
    set(at + 1, "b");
    let joined = edit(
        &engine,
        handle,
        json!({ "type": "join", "chapter": chapter, "block": at + 1 }),
    );
    assert_eq!(joined["caret"], json!({ "block": at, "offset": 4 }));
}

#[test]
fn formats_and_finds_take_code_units_and_refuse_half_a_character() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new();
    let (handle, chapter) = book(&engine, dir.path());
    let at = body(&engine, handle, &chapter);
    edit(
        &engine,
        handle,
        json!({ "type": "setText", "chapter": chapter, "block": at, "text": "😀 bold" }),
    );
    edit(
        &engine,
        handle,
        json!({ "type": "format", "chapter": chapter, "block": at,
                "from": 3, "to": 7, "style": "bold", "on": true }),
    );
    let runs = blocks(&engine, handle, &chapter)[at]["runs"].clone();
    assert_eq!(runs[1]["text"], "bold");
    assert_eq!(runs[1]["bold"], json!(true));
    assert_eq!(runs[0]["bold"], json!(false));
    let found = engine
        .find(request(json!({ "handle": handle, "query": "bold" })))
        .unwrap();
    assert_eq!(
        found["matches"],
        json!([{
            "chapter": chapter, "block": at, "from": 3, "to": 7, "found": "bold"
        }])
    );
    let replaced = engine
        .replace(request(json!({
            "handle": handle, "matches": found["matches"], "with": "new",
        })))
        .unwrap();
    assert_eq!(replaced["chapters"], json!([chapter]));
    assert_eq!(blocks(&engine, handle, &chapter)[at]["text"], "😀 new");
    let half = engine.edit(request(json!({ "handle": handle, "op":
        { "type": "split", "chapter": chapter, "block": at, "at": 1 } })));
    assert_eq!(half.unwrap_err().kind, "BadRequest");
}

#[test]
fn chapters_and_details_change_and_undo_answers_what_came_back() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new();
    let (handle, chapter) = book(&engine, dir.path());
    let added = edit(
        &engine,
        handle,
        json!({ "type": "addChapter", "at": 1, "title": "Two" }),
    );
    let second = added["added"].as_str().unwrap().to_owned();
    assert_eq!(added["structure"], json!(true));
    assert_eq!(added["chapterList"][1]["id"], second.as_str());
    let moved = edit(
        &engine,
        handle,
        json!({ "type": "moveChapter", "chapter": second, "to": 0 }),
    );
    assert_eq!(moved["chapterList"][0]["title"], "Two");
    assert_eq!(moved["chapterList"][1]["id"], chapter.as_str());
    let named = edit(
        &engine,
        handle,
        json!({ "type": "setMetadata", "title": "New", "authors": ["B", "C"] }),
    );
    assert_eq!(named["title"], "New");
    assert_eq!(named["authors"], json!(["B", "C"]));
    let back = engine.undo(request(json!({ "handle": handle }))).unwrap();
    assert_eq!(back["metadata"], json!(true));
    assert_eq!(back["title"], "T");
    assert_eq!(back["canRedo"], json!(true));
}

#[test]
fn a_failure_is_named_and_a_closed_book_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new();
    let missing = engine.open(request(json!({ "path": dir.path().join("no.epub") })));
    assert!(missing.is_err());
    std::fs::write(dir.path().join("x.epub"), b"not a book").unwrap();
    let bad = engine.open(request(json!({ "path": dir.path().join("x.epub") })));
    assert_eq!(bad.unwrap_err().kind, "NotABook");
    let (handle, chapter) = book(&engine, dir.path());
    let none = engine.blocks(request(json!({ "handle": handle, "chapter": "nope" })));
    assert_eq!(none.unwrap_err().kind, "NoChapter");
    let refused = engine.edit(request(json!({ "handle": handle, "op":
        { "type": "deleteChapter", "chapter": chapter } })));
    assert_eq!(refused.unwrap_err().kind, "Refused");
    assert_eq!(
        engine.close(request(json!({ "handle": handle })))["closed"],
        json!(true)
    );
    let gone = engine.blocks(request(json!({ "handle": handle, "chapter": chapter })));
    assert_eq!(gone.unwrap_err().kind, "UnknownHandle");
}
