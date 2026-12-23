// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used)]

#[path = "../../kernkraft-pptx/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_slides_engine::{
    Engine, FontsRequest, HandleRequest, Memory, OpenRequest, RenderRequest, SearchRequest,
    SlideRequest, ThumbnailRequest,
};
use serde_json::{json, Value};

/// An engine whose painter is the processor's: a folder that cannot be
/// written takes no GPU.
fn engine() -> Engine {
    Engine::new(PathBuf::from("/dev/null/painter"), Memory::default())
}

fn opened(engine: &Engine) -> (i64, Value) {
    let square = shape(2, "", &format!("{}{RED}", xfrm(10, 10, 20, 20)), "");
    let words = shape(3, "", &xfrm(100, 100, 300, 50), "Find these Words");
    let builder = Builder::new(vec![Slide::with(&format!("{square}{words}"))]);
    let fields = engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
        })
        .unwrap();
    (fields["handle"].as_i64().unwrap(), Value::Object(fields))
}

fn layers(engine: &Engine, handle: i64) -> Value {
    Value::Object(engine.slide(SlideRequest { handle, slide: 256 }).unwrap())
}

fn render(handle: i64, layer: u64, revision: u64) -> RenderRequest {
    RenderRequest {
        handle,
        slide: 256,
        layer,
        revision,
        scale: 2.0,
        area: None,
        job: None,
    }
}

#[test]
fn a_deck_opens_with_its_slides_and_how_it_paints() {
    let engine = engine();
    let (_, fields) = opened(&engine);
    assert_eq!(
        fields["slides"],
        json!([{ "id": 256, "name": "", "hidden": false }])
    );
    assert_eq!(
        (&fields["width"], &fields["height"]),
        (&json!(720.0), &json!(540.0))
    );
    assert_eq!(fields["readOnly"], false);
    assert_eq!(fields["backend"]["gpu"], false);
    assert_eq!(fields["backend"]["reason"], "NoGpu");
}

#[test]
fn a_layer_is_rendered_where_it_stands() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let slide = layers(&engine, handle);
    let square = &slide["layers"][0];
    assert_eq!(square["rect"], json!([10.0, 10.0, 20.0, 20.0]));
    assert_eq!(square["kind"], "shape");
    let id = square["id"].as_u64().unwrap();
    let (fields, pixels) = engine.render(render(handle, id, 1)).unwrap();
    assert_eq!((&fields["left"], &fields["top"]), (&json!(20), &json!(20)));
    assert_eq!(
        (&fields["width"], &fields["height"]),
        (&json!(40), &json!(40))
    );
    assert_eq!(pixels.len(), 40 * 40 * 4);
    assert_eq!(&pixels[(20 * 40 + 20) * 4..][..4], [255, 0, 0, 255]);
}

#[test]
fn a_thumbnail_holds_the_whole_slide() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let (fields, pixels) = engine
        .thumbnail(ThumbnailRequest {
            handle,
            slide: 256,
            width: 72,
            job: None,
        })
        .unwrap();
    assert_eq!(
        (&fields["width"], &fields["height"]),
        (&json!(72), &json!(54))
    );
    // The square's middle, at 20 pt of 720 in 72 pixels.
    assert_eq!(&pixels[(2 * 72 + 2) * 4..][..4], [255, 0, 0, 255]);
}

#[test]
fn text_and_search_say_where_words_stand() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let text = Value::Object(engine.text(SlideRequest { handle, slide: 256 }).unwrap());
    assert_eq!(text["shapes"][0]["lines"][0]["text"], "Find these Words");
    let search = |query: &str, match_case| {
        let request: SearchRequest = serde_json::from_value(json!({
            "handle": handle, "query": query, "options": { "matchCase": match_case }
        }))
        .unwrap();
        engine.search(request).unwrap()["matches"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(search("words", false), 1);
    assert_eq!(search("words", true), 0);
}

#[test]
fn a_picture_asked_of_an_older_drawing_is_outdated() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let id = layers(&engine, handle)["layers"][0]["id"].as_u64().unwrap();
    engine
        .set_system_fonts(FontsRequest { paths: Vec::new() }, &[handle])
        .unwrap();
    let error = engine.render(render(handle, id, 1)).unwrap_err();
    assert_eq!(error.kind, "Outdated");
    assert_eq!(layers(&engine, handle)["layers"][0]["revision"], 2);
    engine.render(render(handle, id, 2)).unwrap();
}

#[test]
fn a_closed_deck_is_gone() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    assert_eq!(engine.close(HandleRequest { handle })["closed"], true);
    let error = engine
        .slide(SlideRequest { handle, slide: 256 })
        .unwrap_err();
    assert_eq!(error.kind, "UnknownHandle");
}

fn request<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

/// A place in the text box, shape 3.
fn range(handle: i64, from: usize, to: usize) -> Value {
    let place = |offset| json!({ "paragraph": 0, "offset": offset });
    json!({
        "handle": handle,
        "range": { "target": { "slide": 256, "shape": 3 }, "from": place(from), "to": place(to) },
    })
}

#[test]
fn an_edit_answers_the_layer_to_render_again_and_counts_places_in_utf_16() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let before = layers(&engine, handle);
    let ids: Vec<u64> = before["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["id"].as_u64().unwrap())
        .collect();
    let mut edit = range(handle, 0, 0);
    let insert = |mut at: Value, text: &str| {
        let range = at.as_object_mut().unwrap().remove("range").unwrap();
        json!({ "type": "insertText", "range": range, "text": text })
    };
    // One emoji is two UTF-16 units: the caret after it is at 2.
    edit = json!({ "handle": handle, "edits": [insert(edit, "\u{1F600}")] });
    let made = engine.edit(request(edit)).unwrap();
    assert_eq!(made["caret"]["offset"], json!(2));
    assert_eq!(made["layers"].as_array().unwrap().len(), 1);
    assert_eq!(made["layers"][0]["layer"], json!(ids[1]));
    assert_eq!(made["modified"], json!(true));
    let revision = made["layers"][0]["revision"].as_u64().unwrap();
    assert!(revision > 1);
    assert!(engine.render(render(handle, ids[0], 1)).is_ok());
    let outdated = engine.render(render(handle, ids[1], 1)).unwrap_err();
    assert_eq!(outdated.kind, "Outdated");
    assert!(engine.render(render(handle, ids[1], revision)).is_ok());

    let caret = engine.caret(request(json!({
        "handle": handle,
        "target": { "slide": 256, "shape": 3 },
        "at": { "paragraph": 0, "offset": 2 },
    })));
    assert!(caret.unwrap()["top"][0].as_f64().unwrap() > 107.2);
    // An offset inside the emoji's pair is no place.
    let inside = engine.selection(request(range(handle, 0, 1))).unwrap_err();
    assert_eq!(inside.kind, "BadPosition");

    let found = engine
        .find(request(json!({ "handle": handle, "query": "these" })))
        .unwrap();
    assert_eq!(found["matches"][0]["from"]["offset"], json!(7));
    let undone = engine.undo(HandleRequest { handle }).unwrap();
    assert_eq!(undone["modified"], json!(false));
}

#[test]
fn edits_given_together_are_all_made_or_none() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let target = json!({ "slide": 256, "shape": 3 });
    let split = json!({ "type": "splitParagraph", "target": target, "at": { "paragraph": 0, "offset": 4 } });
    let bad = json!({ "type": "joinParagraph", "target": target, "paragraph": 9 });
    let paragraphs = |engine: &Engine| {
        engine
            .paragraphs(request(json!({ "handle": handle, "target": target })))
            .unwrap()["paragraphs"]
            .clone()
    };
    let refused = engine.edit(request(json!({ "handle": handle, "edits": [split, bad] })));
    assert_eq!(refused.unwrap_err().kind, "BadPosition");
    assert_eq!(paragraphs(&engine), json!(["Find these Words"]));
    let made = engine
        .edit(request(
            json!({ "handle": handle, "edits": [split, split], "name": "twice" }),
        ))
        .unwrap();
    assert_eq!(made["undo"], json!("twice"));
    engine.undo(HandleRequest { handle }).unwrap();
    assert_eq!(paragraphs(&engine), json!(["Find these Words"]));
}
