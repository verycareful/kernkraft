// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Decks over the plugin's commands.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

#[path = "../../kernkraft-pptx/tests/common/mod.rs"]
mod deck;

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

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
        e.kk.slides_render(handle, 256, layer, 1, 1.0, None, None, None, None)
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

#[test]
fn a_deck_is_made_changed_and_saved_over_the_commands() {
    let e = env();
    let window = e.webview("main");
    let themes = invoke(&window, "slides_themes", json!({})).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = json!(kernkraft_tauri::WirePath::from(
        &folder.path().join("new.pptx")
    ));
    let args = json!({ "path": path, "theme": themes["themes"][0]["name"], "width": 960.0, "height": 540.0 });
    invoke(&window, "slides_new", args).unwrap();
    let opened = invoke(&window, "slides_open", json!({ "path": path })).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let request = json!({ "request": { "handle": handle } });
    let layouts = invoke(&window, "slides_layouts", request).unwrap();
    let add = json!({ "type": "slides", "op": { "type": "add", "at": 1, "layout": layouts["layouts"][1]["id"] } });
    let request = json!({ "request": { "handle": handle, "edits": [add] } });
    let made = invoke(&window, "slides_edit", request).unwrap();
    assert_eq!(made["slides"].as_array().unwrap().len(), 2);
    let request = json!({ "request": { "handle": handle, "slide": 256, "moving": [] } });
    invoke(&window, "slides_guides", request).unwrap();
    let request = json!({ "request": { "handle": handle, "slides": [256] } });
    invoke(&window, "slides_copy", request).unwrap();
    let args =
        json!({ "handle": handle, "path": null, "copy": false, "replace": false, "accepted": [] });
    let saved = invoke(&window, "slides_save", args).unwrap();
    assert_eq!(saved["saved"], true);
    let args =
        json!({ "handle": handle, "slide": 256, "path": path, "at": [0.0, 0.0, 10.0, 10.0] });
    // Not a picture: refused.
    assert!(invoke(&window, "slides_insert_picture", args).is_err());
}

#[test]
fn the_systems_date_format_reaches_the_deck() {
    let e = env();
    let args = json!({ "path": square_deck(), "dateFormat": "soon" });
    let opened = invoke(&e.webview("main"), "slides_open", args).unwrap();
    let said = opened["problems"][0]["what"].as_str().unwrap();
    assert!(said.contains("soon"), "{said}");
}

#[test]
fn smartart_is_inserted_read_and_changed_over_the_commands() {
    let e = env();
    let window = e.webview("main");
    let gallery = invoke(&window, "slides_diagram_gallery", json!({})).unwrap();
    assert_eq!(gallery["layouts"].as_array().unwrap().len(), 24);
    let args = json!({ "path": square_deck() });
    let opened = invoke(&window, "slides_open", args).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let op = json!({ "type": "insertDiagram", "layout": gallery["layouts"][0]["id"], "at": [10.0, 10.0, 400.0, 300.0] });
    let edit = json!({ "type": "object", "slide": 256, "op": op });
    let request = json!({ "request": { "handle": handle, "edits": [edit] } });
    let made = invoke(&window, "slides_edit", request).unwrap();
    let shape = made["shapes"][0].as_u64().unwrap();
    let request = json!({ "request": { "handle": handle, "slide": 256, "shape": shape } });
    let data = invoke(&window, "slides_diagram", request.clone()).unwrap();
    assert_eq!(data["items"][0]["text"], "Item 1");
    let point = data["items"][0]["id"].clone();
    let edits = [
        json!({ "type": "diagram", "slide": 256, "shape": shape, "op": { "type": "setText", "point": point, "text": "First" } }),
        json!({ "type": "diagram", "slide": 256, "shape": shape, "op": { "type": "addPoint", "near": point, "place": "below", "text": "Under it" } }),
        json!({ "type": "diagram", "slide": 256, "shape": shape, "op": { "type": "setColours", "colours": gallery["colours"][6]["id"] } }),
    ];
    let change = json!({ "request": { "handle": handle, "edits": edits } });
    invoke(&window, "slides_edit", change).unwrap();
    let data = invoke(&window, "slides_diagram", request).unwrap();
    assert_eq!(data["items"][0]["text"], "First");
    assert_eq!(data["items"][0]["children"][0]["text"], "Under it");
    assert_eq!(data["colours"], gallery["colours"][6]["id"]);
}

#[test]
fn a_show_is_run_over_the_commands() {
    let e = env();
    let window = e.webview("main");
    let args = json!({ "path": square_deck() });
    let opened = invoke(&window, "slides_open", args).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let request = json!({ "request": { "handle": handle, "op": { "type": "start" } } });
    let begun = invoke(&window, "slides_show", request).unwrap();
    assert_eq!(begun["slide"], 256);
    let request = json!({ "request": { "handle": handle, "slide": 256 } });
    let frame = invoke(&window, "slides_frame", request.clone()).unwrap();
    assert_eq!(frame["layers"], json!([]));
    let transition = invoke(&window, "slides_transition", request).unwrap();
    assert_eq!(transition["kind"], "none");
    let request = json!({ "request": { "handle": handle, "slide": 256, "width": 72 } });
    invoke(&window, "slides_still", request).unwrap();
    let request =
        json!({ "request": { "handle": handle, "from": 256, "to": 256, "ms": 0.0, "width": 72 } });
    invoke(&window, "slides_morph_picture", request).unwrap();
}

#[test]
fn a_model_is_put_in_and_drawn_over_the_commands() {
    let e = env();
    let window = e.webview("main");
    let args = json!({ "path": square_deck() });
    let opened = invoke(&window, "slides_open", args).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    // One triangle facing front, written by hand from the glTF 2.0
    // specification.
    let asset = r#"{"asset":{"version":"2.0"},"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
        "bufferViews":[{"buffer":0,"byteLength":36}],"buffers":[{"byteLength":36}]}"#;
    let mut header = asset.as_bytes().to_vec();
    while !header.len().is_multiple_of(4) {
        header.push(b' ');
    }
    let corners: [f32; 9] = [-1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 0.0, 1.0, 0.0];
    let mut glb = b"glTF".to_vec();
    glb.extend(2_u32.to_le_bytes());
    glb.extend(((12 + 8 + header.len() + 8 + 36) as u32).to_le_bytes());
    glb.extend((header.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(header);
    glb.extend(36_u32.to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(corners.iter().flat_map(|v| v.to_le_bytes()));
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("shape.glb");
    std::fs::write(&path, glb).unwrap();
    let args = json!({ "handle": handle, "slide": 256, "path": kernkraft_tauri::WirePath::from(&path), "at": [0.0, 0.0, 20.0, 20.0] });
    let made = invoke(&window, "slides_insert_model", args).unwrap();
    let shape = made["shapes"][0].clone();
    let args = json!({ "handle": handle, "slide": 256, "shape": shape });
    let info = invoke(&window, "slides_model_info", args).unwrap();
    assert_eq!(info["turns"], json!([0.0, 0.0, 0.0]));
    let request = json!({ "request": {
        "handle": handle, "slide": 256, "shape": shape, "drag": [20.0, 0.0] } });
    invoke(&window, "slides_model_picture", request).unwrap();
}

#[test]
fn a_password_is_set_and_asked_for_over_the_commands() {
    let e = env();
    let window = e.webview("main");
    let opened = invoke(&window, "slides_open", json!({ "path": square_deck() })).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let request = json!({ "request": { "handle": handle, "password": "moss" } });
    let set = invoke(&window, "slides_set_password", request).unwrap();
    assert_eq!(set["protected"], true);
    let folder = tempfile::tempdir().unwrap();
    let path = json!(kernkraft_tauri::WirePath::from(
        &folder.path().join("locked.pptx")
    ));
    let args = json!({ "handle": handle, "path": path, "copy": false, "replace": false,
        "accepted": [] });
    invoke(&window, "slides_save", args).unwrap();
    let refused = invoke(&window, "slides_open", json!({ "path": path })).unwrap_err();
    assert_eq!(refused["kind"], "PasswordNeeded");
    let args = json!({ "path": path, "password": "moss" });
    assert_eq!(
        invoke(&window, "slides_open", args).unwrap()["protected"],
        true
    );
}

#[test]
fn a_deck_is_exported_to_names_that_are_not_utf_8() {
    let e = env();
    let window = e.webview("main");
    let opened = invoke(&window, "slides_open", json!({ "path": square_deck() })).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let folder = tempfile::tempdir().unwrap();
    // 0xFF is no byte of any UTF-8 text.
    let pdf = folder
        .path()
        .join(OsString::from_vec(b"deck \xff.pdf".to_vec()));
    let request = json!({ "request": {
        "handle": handle, "path": kernkraft_tauri::WirePath::from(&pdf)
    } });
    invoke(&window, "slides_export_pdf", request).unwrap();
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    let png = folder
        .path()
        .join(OsString::from_vec(b"slide \xff.png".to_vec()));
    let request = json!({ "request": {
        "handle": handle, "slide": 256, "width": 64,
        "path": kernkraft_tauri::WirePath::from(&png)
    } });
    invoke(&window, "slides_export_picture", request).unwrap();
    assert!(std::fs::read(&png).unwrap().starts_with(b"\x89PNG"));
    // A relative path is refused, as every other path on the wire is.
    let request = json!({ "request": {
        "handle": handle, "path": { "k": "Utf8", "v": "deck.pdf" }
    } });
    let refused = invoke(&window, "slides_export_pdf", request).unwrap_err();
    assert_eq!(refused["kind"], "NotAbsolute");
}

#[path = "../../kernkraft-vba/tests/support/project_file.rs"]
mod project_file;

/// A macro that asks for a name and shows it.
fn macro_deck() -> Value {
    let mut builder = Builder::new(vec![Slide::with("")]);
    builder.parts.push((
        "ppt/vbaProject.bin".to_owned(),
        project_file::file(&[(
            "Module1",
            true,
            "Sub Main()\r\nMsgBox InputBox(\"Name?\")\r\nEnd Sub\r\n",
        )]),
    ));
    builder.presentation_rels.push((
        "rId9".to_owned(),
        "http://schemas.microsoft.com/office/2006/relationships/vbaProject".to_owned(),
        "vbaProject.bin".to_owned(),
    ));
    json!(kernkraft_tauri::WirePath::from(&builder.file()))
}

#[test]
fn a_macro_waits_for_each_answer_and_can_be_stopped() {
    let e = env();
    let window = e.webview("main");
    let opened = invoke(&window, "slides_open", json!({ "path": macro_deck() })).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let request = json!({ "request": { "handle": handle } });
    let found = invoke(&window, "slides_macros", request.clone()).unwrap();
    assert_eq!(found["macros"][0]["name"], "Module1.Main");

    let run = || serde_json::from_value(json!({ "handle": handle, "name": "Main" })).unwrap();
    let mut asked = Vec::new();
    let done =
        e.kk.slides_run_macro(run(), |event| {
            let answer = match event["type"].as_str() {
                Some("input") => json!({ "text": "Kern" }),
                _ => json!({ "button": 1 }),
            };
            asked.push(event);
            // The webview answers from another command, on another thread.
            let kk = e.kk.clone();
            std::thread::spawn(move || {
                while kk.slides_answer_macro(handle, answer.clone()).unwrap()["answered"] == false {
                    std::thread::yield_now();
                }
            });
            true
        })
        .unwrap();
    assert_eq!(done["error"], Value::Null);
    assert_eq!(asked[1]["prompt"], "Kern");

    // Stopping gives up the question it waits on.
    let kk = e.kk.clone();
    let done =
        e.kk.slides_run_macro(run(), |_| {
            let kk = kk.clone();
            std::thread::spawn(move || {
                let request = serde_json::from_value(json!({ "handle": handle })).unwrap();
                kk.slides_stop_macro(request).unwrap();
            });
            true
        })
        .unwrap();
    assert_ne!(done["error"], Value::Null);
    let answered = e.kk.slides_answer_macro(handle, json!({})).unwrap();
    assert_eq!(answered["answered"], false);
}
