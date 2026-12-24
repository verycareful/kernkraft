// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Books and new PDFs over the plugin's commands.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{env, invoke, w};
use serde_json::json;

#[test]
fn a_book_is_made_edited_and_saved_over_the_commands() {
    let e = env();
    let window = e.webview("main");
    let folder = tempfile::tempdir().unwrap();
    let path = json!(w(&folder.path().join("new.epub")));
    let args = json!({ "path": path, "title": "T", "author": "A", "language": "en",
                       "chapterTitle": "One" });
    let made = invoke(&window, "epub_create", args).unwrap();
    let handle = made["handle"].as_i64().unwrap();
    let chapter = made["chapters"][0]["id"].clone();
    let args = json!({ "handle": handle, "chapter": chapter });
    let blocks = invoke(&window, "epub_blocks", args).unwrap();
    let at = blocks["blocks"].as_array().unwrap().len() - 1;
    let op = json!({ "type": "setText", "chapter": chapter, "block": at, "text": "words" });
    let request = json!({ "request": { "handle": handle, "op": op } });
    let edited = invoke(&window, "epub_edit", request).unwrap();
    assert_eq!(edited["modified"], true);
    let found = invoke(
        &window,
        "epub_find",
        json!({ "handle": handle, "query": "words", "matchCase": false, "wholeWord": false }),
    )
    .unwrap();
    assert_eq!(found["matches"][0]["to"], 5);
    let args = json!({ "handle": handle, "path": null, "copy": false, "replace": false,
                       "accepted": [] });
    assert_eq!(invoke(&window, "epub_save", args).unwrap()["saved"], true);
    let closed = invoke(&window, "epub_close", json!({ "handle": handle })).unwrap();
    assert_eq!(closed["closed"], true);
}

#[test]
fn a_new_pdf_is_written_over_the_commands() {
    let e = env();
    let window = e.webview("main");
    let folder = tempfile::tempdir().unwrap();
    let out = json!(w(&folder.path().join("new.pdf")));
    let args = json!({ "out": out, "width": 612.0, "height": 792.0, "pages": 2 });
    let made = invoke(&window, "pdf_new", args.clone()).unwrap();
    assert_eq!(made, out);
    assert_eq!(
        invoke(&window, "pdf_new", args).unwrap_err()["kind"],
        "Exists"
    );
}
