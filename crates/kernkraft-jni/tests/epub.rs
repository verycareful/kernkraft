// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Books through the string layer the exports wrap.

mod common;

use common::{failure_kind, ok};
use kernkraft_jni::epub::Books;
use serde_json::json;

#[test]
fn a_book_is_made_edited_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let books = Books::new();
    let path = dir.path().join("b.epub");
    let made = ok(&books.create(
        &json!({ "path": path, "title": "T", "author": "A", "language": "en",
                 "chapterTitle": "One" })
        .to_string(),
    ));
    let handle = made["handle"].as_i64().unwrap();
    let chapter = made["chapters"][0]["id"].clone();
    let blocks = ok(&books.blocks(&json!({ "handle": handle, "chapter": chapter }).to_string()));
    let at = blocks["blocks"].as_array().unwrap().len() - 1;
    ok(&books.edit(
        &json!({ "handle": handle, "op":
            { "type": "setText", "chapter": chapter, "block": at, "text": "words" } })
        .to_string(),
    ));
    ok(&books.save(&json!({ "handle": handle }).to_string()));
    ok(&books.close(&json!({ "handle": handle }).to_string()));
    let again = ok(&books.open(&json!({ "path": path }).to_string()));
    let handle = again["handle"].as_i64().unwrap();
    let blocks = ok(&books.blocks(&json!({ "handle": handle, "chapter": chapter }).to_string()));
    assert_eq!(blocks["blocks"][at]["text"], json!("words"));
}

#[test]
fn a_picture_that_is_not_there_is_named_and_a_bad_request_too() {
    let books = Books::new();
    assert_eq!(failure_kind(&books.image("{", &mut [])), "BadRequest");
    assert_eq!(
        failure_kind(&books.image_info(r#"{"handle":99,"entry":"x"}"#)),
        "UnknownHandle"
    );
}
