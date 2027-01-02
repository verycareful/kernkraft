// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The show as the applications drive it: moves, the frames of the
//! animations and transitions, and the pictures of a moment.

#![allow(clippy::unwrap_used)]

#[path = "../../kernkraft-pptx/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_slides_engine::{
    Engine, FrameRequest, Memory, MorphPictureRequest, OpenRequest, ShowRequest, StillRequest,
    TransitionRequest,
};
use serde_json::{json, Value};

fn engine() -> Engine {
    Engine::new(PathBuf::from("/dev/null/painter"), Memory::default())
}

/// Shape 2 appears at the first click.
const APPEAR: &str = "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" nodeType=\"tmRoot\"><p:childTnLst>\
    <p:seq><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>\
    <p:par><p:cTn id=\"3\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst>\
    <p:par><p:cTn id=\"4\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
    <p:set><p:cBhvr><p:cTn id=\"5\" dur=\"1\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl>\
    <p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr>\
    <p:to><p:strVal val=\"visible\"/></p:to></p:set>\
    </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>\
    </p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>";

fn red(x: i64) -> String {
    shape(2, "", &format!("{}{RED}", xfrm(x, 10, 100, 50)), "")
}

/// A first slide whose square appears on a click, and a second that arrives
/// by `transition`.
fn opened(engine: &Engine, transition: &str) -> i64 {
    let mut first = Slide::with(&red(10));
    first.after = APPEAR.to_owned();
    let mut second = Slide::with(&red(300));
    second.after = transition.to_owned();
    let builder = Builder::new(vec![first, second]);
    let fields = engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap();
    fields["handle"].as_i64().unwrap()
}

const FADE: &str = "<p:transition spd=\"slow\"><p:fade/></p:transition>";

fn show(engine: &Engine, handle: i64, op: Value) -> Value {
    let request: ShowRequest =
        serde_json::from_value(json!({ "handle": handle, "op": op })).unwrap();
    Value::Object(engine.show(request).unwrap())
}

fn frame(engine: &Engine, handle: i64, step: usize) -> Value {
    let request: FrameRequest =
        serde_json::from_value(json!({ "handle": handle, "slide": 256, "step": step })).unwrap();
    Value::Object(engine.frame(request).unwrap())
}

fn still(engine: &Engine, handle: i64, request: Value) -> (Value, Vec<u8>) {
    let mut fields = request;
    fields["handle"] = json!(handle);
    let request: StillRequest = serde_json::from_value(fields).unwrap();
    let (answer, pixels) = engine.still(request).unwrap();
    (Value::Object(answer), pixels)
}

fn reds(pixels: &[u8]) -> usize {
    pixels.chunks(4).filter(|p| *p == [255, 0, 0, 255]).count()
}

#[test]
fn the_show_answers_where_it_stands_after_each_move() {
    let engine = engine();
    let handle = opened(&engine, FADE);
    let begun = show(&engine, handle, json!({ "type": "start" }));
    assert_eq!(
        begun["move"],
        json!({ "type": "slide", "from": null, "to": 256, "forward": true })
    );
    assert_eq!((&begun["step"], &begun["clicks"]), (&json!(0), &json!(1)));
    assert_eq!(begun["following"], 257);
    let step = show(&engine, handle, json!({ "type": "next" }));
    assert_eq!(step["move"], json!({ "type": "step" }));
    assert_eq!(step["step"], 1);
    let on = show(&engine, handle, json!({ "type": "next" }));
    assert_eq!(
        on["move"],
        json!({ "type": "slide", "from": 256, "to": 257, "forward": true })
    );
    assert_eq!(on["transition"]["kind"], "fade");
    assert_eq!(on["transition"]["duration"], 1000.0);
    let end = show(&engine, handle, json!({ "type": "next" }));
    assert_eq!(end["move"], json!({ "type": "end" }));
    assert_eq!(end["slide"], Value::Null);
    let out = show(&engine, handle, json!({ "type": "stop" }));
    assert_eq!(out["move"], json!({ "type": "exit" }));
}

#[test]
fn a_move_before_the_show_starts_is_refused() {
    let engine = engine();
    let handle = opened(&engine, FADE);
    let request: ShowRequest =
        serde_json::from_value(json!({ "handle": handle, "op": { "type": "next" } })).unwrap();
    assert_eq!(engine.show(request).unwrap_err().kind, "BadRequest");
}

#[test]
fn the_frame_says_what_each_step_shows() {
    let engine = engine();
    let handle = opened(&engine, FADE);
    let before = frame(&engine, handle, 0);
    let piece = &before["layers"][0]["pieces"][0];
    assert_eq!(before["layers"][0]["shape"], 2);
    assert_eq!(piece["visible"], false);
    assert_eq!(piece["part"], Value::Null);
    let after = frame(&engine, handle, 1);
    assert_eq!(after["layers"][0]["pieces"][0]["visible"], true);
}

#[test]
fn a_transition_is_given_as_pieces_of_the_two_slides() {
    let engine = engine();
    let handle = opened(&engine, FADE);
    let request: TransitionRequest =
        serde_json::from_value(json!({ "handle": handle, "slide": 257, "ms": 500.0 })).unwrap();
    let found = Value::Object(engine.transition(request).unwrap());
    let sides: Vec<&str> = found["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["side"].as_str().unwrap())
        .collect();
    assert_eq!(sides, ["from", "to"]);
    assert_eq!(found["pieces"][1]["vertices"].as_array().unwrap().len(), 4);
}

#[test]
fn a_still_shows_the_slide_as_the_step_leaves_it() {
    let engine = engine();
    let handle = opened(&engine, FADE);
    let width = 720;
    let (answer, before) = still(
        &engine,
        handle,
        json!({ "slide": 256, "step": 0, "width": width }),
    );
    assert_eq!(answer["width"], 720);
    assert_eq!(reds(&before), 0);
    let (_, after) = still(&engine, handle, json!({ "slide": 256, "width": width }));
    assert_eq!(reds(&after), 100 * 50);
}

#[test]
fn a_morph_ends_on_the_arriving_slide() {
    let engine = engine();
    let morph = "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
        <mc:Choice xmlns:p159=\"http://schemas.microsoft.com/office/powerpoint/2015/09/main\" Requires=\"p159\">\
        <p:transition xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" p14:dur=\"2000\">\
        <p159:morph option=\"byObject\"/></p:transition></mc:Choice></mc:AlternateContent>";
    let handle = opened(&engine, morph);
    let request: MorphPictureRequest = serde_json::from_value(
        json!({ "handle": handle, "from": 256, "to": 257, "ms": 2000.0, "width": 720 }),
    )
    .unwrap();
    let (_, morphed) = engine.morph_picture(request).unwrap();
    let (_, arrived) = still(&engine, handle, json!({ "slide": 257, "width": 720 }));
    assert_eq!(reds(&morphed), reds(&arrived));
    assert_eq!(morphed, arrived);
}

#[test]
fn media_is_listed_and_read_by_range() {
    let engine = engine();
    let film = "<p:pic><p:nvPicPr><p:cNvPr id=\"2\" name=\"film\"/><p:cNvPicPr/><p:nvPr><a:videoFile r:link=\"rId2\"/></p:nvPr></p:nvPicPr>\
        <p:blipFill/><p:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"635000\"/></a:xfrm></p:spPr></p:pic>";
    let mut slide = Slide::with(film);
    slide.rels.push((
        "rId2".to_owned(),
        "video".to_owned(),
        "../media/media1.mp4".to_owned(),
    ));
    let mut builder = Builder::new(vec![slide]);
    builder
        .parts
        .push(("ppt/media/media1.mp4".to_owned(), (0..50u8).collect()));
    let fields = engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap();
    let handle = fields["handle"].as_i64().unwrap();
    let request = serde_json::from_value(json!({ "handle": handle, "slide": 256 })).unwrap();
    let found = Value::Object(engine.media(request).unwrap());
    let clip = &found["clips"][0];
    assert_eq!(clip["kind"], "video");
    assert_eq!(
        clip["source"],
        json!({ "embedded": true, "contentType": "video/mp4", "size": 50 })
    );
    assert_eq!(clip["start"], "whenClicked");
    let request = serde_json::from_value(
        json!({ "handle": handle, "slide": 256, "shape": 2, "from": 40, "length": 100 }),
    )
    .unwrap();
    let (answer, bytes) = engine.media_bytes(request).unwrap();
    assert_eq!(answer["from"], 40);
    assert_eq!(bytes, (40..50).collect::<Vec<u8>>());
}

#[test]
fn an_effect_and_a_custom_show_are_added_over_edits() {
    let engine = engine();
    let handle = opened(&engine, FADE);
    let add = json!({ "type": "timing", "slide": 257, "op": {
        "type": "addEffect", "shape": 2, "class": "entrance", "effect": "wipe",
        "option": "left", "start": "onClick" } });
    let custom =
        json!({ "type": "customShow", "op": { "type": "add", "name": "s", "slides": [257] } });
    let request =
        serde_json::from_value(json!({ "handle": handle, "edits": [add, custom] })).unwrap();
    engine.edit(request).unwrap();
    let request = serde_json::from_value(json!({ "handle": handle, "slide": 257 })).unwrap();
    let found = Value::Object(engine.animations(request).unwrap());
    assert_eq!(found["effects"][0]["effect"], "wipe");
    assert_eq!(found["effects"][0]["option"], "left");
    assert_eq!(found["customShows"][0]["slides"], json!([257]));
}

#[test]
fn a_clip_is_inserted_from_a_file() {
    let engine = engine();
    let handle = opened(&engine, FADE);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("tone.wav");
    std::fs::write(&path, [1u8; 32]).unwrap();
    let request = serde_json::from_value(
        json!({ "handle": handle, "slide": 257, "path": path, "at": [0.0, 0.0, 50.0, 50.0] }),
    )
    .unwrap();
    engine.insert_media(request).unwrap();
    let request = serde_json::from_value(json!({ "handle": handle, "slide": 257 })).unwrap();
    let found = Value::Object(engine.media(request).unwrap());
    assert_eq!(found["clips"][0]["kind"], "audio");
    let shape = found["clips"][0]["shape"].clone();
    let track = folder.path().join("spoken.vtt");
    std::fs::write(&track, "WEBVTT\n").unwrap();
    let request = serde_json::from_value(
        json!({ "handle": handle, "slide": 257, "shape": shape, "path": track }),
    )
    .unwrap();
    engine.add_caption(request).unwrap();
    let request = serde_json::from_value(json!({ "handle": handle, "slide": 257 })).unwrap();
    let found = Value::Object(engine.media(request).unwrap());
    assert_eq!(found["clips"][0]["captions"][0]["label"], "spoken");
    let remove = json!({ "type": "object", "slide": 257, "op": {
        "type": "setMedia", "shape": shape, "change": { "removeCaptions": true } } });
    let request = serde_json::from_value(json!({ "handle": handle, "edits": [remove] })).unwrap();
    engine.edit(request).unwrap();
    let request = serde_json::from_value(json!({ "handle": handle, "slide": 257 })).unwrap();
    let found = Value::Object(engine.media(request).unwrap());
    assert_eq!(found["clips"][0]["captions"], json!([]));
}

/// A GLB of one triangle facing front, written by hand from the glTF 2.0
/// specification.
fn triangle() -> Vec<u8> {
    let corners: [f32; 9] = [-1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 0.0, 1.0, 0.0];
    let bin: Vec<u8> = corners.iter().flat_map(|v| v.to_le_bytes()).collect();
    let asset = r#"{"asset":{"version":"2.0"},"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
        "bufferViews":[{"buffer":0,"byteLength":36}],"buffers":[{"byteLength":36}]}"#;
    let mut json = asset.as_bytes().to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut out = b"glTF".to_vec();
    out.extend(2_u32.to_le_bytes());
    out.extend(((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

#[test]
fn a_model_is_inserted_turned_and_drawn() {
    let engine = engine();
    let handle = opened(&engine, FADE);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("shape.glb");
    std::fs::write(&path, triangle()).unwrap();
    let request = serde_json::from_value(
        json!({ "handle": handle, "slide": 257, "path": path, "at": [0.0, 0.0, 100.0, 100.0] }),
    )
    .unwrap();
    let made = Value::Object(engine.insert_model(request).unwrap());
    let shape = made["shapes"][0].clone();
    let info = |engine: &Engine| {
        let request =
            serde_json::from_value(json!({ "handle": handle, "slide": 257, "shape": shape }))
                .unwrap();
        Value::Object(engine.model_info(request).unwrap())
    };
    assert_eq!(info(&engine)["turns"], json!([0.0, 0.0, 0.0]));
    assert_eq!(info(&engine)["animations"], json!([]));
    let request = serde_json::from_value(json!({
        "handle": handle, "slide": 257, "shape": shape, "drag": [40.0, 0.0], "moving": true
    }))
    .unwrap();
    let (fields, pixels) = engine.model_picture(request).unwrap();
    let size = |at: usize| fields["size"][at].as_f64().unwrap();
    // Turned 40 degrees, the triangle is narrower than it is tall.
    assert!(size(0) < size(1), "{fields:?}");
    assert_eq!(
        pixels.len() as u64,
        4 * fields["width"].as_u64().unwrap() * fields["height"].as_u64().unwrap()
    );
    assert!(pixels.chunks(4).any(|p| p[3] != 0));
    // The drag's end makes the same turns.
    let turn = json!({ "type": "object", "slide": 257, "op": {
        "type": "rotateModel", "shape": shape, "aboutUp": 40.0, "aboutRight": 0.0 } });
    let request = serde_json::from_value(json!({ "handle": handle, "edits": [turn] })).unwrap();
    engine.edit(request).unwrap();
    let turned = info(&engine)["turns"][1].as_f64().unwrap();
    assert!((turned - 40.0).abs() < 1e-4, "{turned}");
}
