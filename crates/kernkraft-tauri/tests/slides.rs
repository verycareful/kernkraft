// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Decks over the plugin's commands.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

#[path = "../../kernkraft-pptx/tests/common/mod.rs"]
mod deck;

use common::{env, invoke};
use deck::{shape, xfrm, Builder, Slide, RED};
use serde_json::{json, Value};

fn square_deck() -> Value {
    let square = shape(2, "", &format!("{}{RED}", xfrm(10, 10, 20, 20)), "");
    let path = Builder::new(vec![Slide::with(&square)]).file();
    json!(kernkraft_tauri::WirePath::from(&path))
}

#[test]
fn a_layer_is_drawn_as_one_frame() {
    let e = env();
    let args = json!({ "path": square_deck() });
    let opened = invoke(&e.webview("main"), "slides_open", args).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let slide = e.kk.slides_slide(handle, 256).unwrap();
    let layer = slide["layers"][0]["id"].as_u64().unwrap();
    let frame =
        e.kk.slides_render(handle, 256, layer, 1, 1.0, None, None)
            .unwrap();
    let length = u32::from_le_bytes(frame[..4].try_into().unwrap()) as usize;
    let answer: Value = serde_json::from_slice(&frame[4..4 + length]).unwrap();
    assert_eq!(answer["width"], 20);
    assert_eq!(frame.len(), 4 + length + 20 * 20 * 4);
}

#[test]
fn a_deck_is_edited_and_undone_over_the_commands() {
    let e = env();
    let window = e.webview("main");
    let args = json!({ "path": square_deck() });
    let opened = invoke(&window, "slides_open", args).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let place = json!({ "paragraph": 0, "offset": 0 });
    let range = json!({ "target": { "slide": 256, "shape": 2 }, "from": place, "to": place });
    let edit = json!({ "type": "insertText", "range": range, "text": "hi" });
    let request = json!({ "request": { "handle": handle, "edits": [edit] } });
    let made = invoke(&window, "slides_edit", request).unwrap();
    assert_eq!(made["caret"]["offset"], 2);
    assert_eq!(made["modified"], true);
    let request = json!({ "request": { "handle": handle } });
    let undone = invoke(&window, "slides_undo", request).unwrap();
    assert_eq!(undone["modified"], false);
}
