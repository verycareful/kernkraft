// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Decks through the string layer the exports wrap.

mod common;

use common::{failure_kind, ok};
use kernkraft_jni::slides::{with_slides, Slides};
use kernkraft_slides_engine::Memory;
use serde_json::json;

fn slides(dir: &std::path::Path) -> Slides {
    Slides::new(dir.join("painter"), Memory::default())
}

#[test]
fn a_new_deck_is_opened_drawn_edited_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let slides = slides(dir.path());
    let theme = ok(&slides.themes("{}"))["themes"][0]["name"].clone();
    let path = dir.path().join("d.pptx");
    let request = json!({ "theme": theme, "width": 720.0, "height": 405.0, "path": path });
    ok(&slides.new_deck(&request.to_string()));
    let opened = ok(&slides.open(&json!({ "path": path }).to_string()));
    let handle = opened["handle"].as_i64().unwrap();
    let slide = opened["slides"][0]["id"].as_u64().unwrap();
    let answer = ok(&slides.slide(&json!({ "handle": handle, "slide": slide }).to_string()));
    let layer = &answer["background"];
    let render = json!({
        "handle": handle, "slide": slide, "layer": layer["id"],
        "revision": layer["revision"], "scale": 1.0,
    })
    .to_string();
    let bounds: Vec<f64> = layer["bounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let fits = 4 * (bounds[2].ceil() as usize + 1) * (bounds[3].ceil() as usize + 1);
    let mut buffer = vec![0; fits];
    let drawn = ok(&slides.render(&render, &mut buffer));
    let size = 4 * drawn["width"].as_u64().unwrap() * drawn["height"].as_u64().unwrap();
    assert!(size > 0 && size <= fits as u64, "{drawn} {layer}");
    assert_eq!(
        failure_kind(&slides.render(&render, &mut [0; 4])),
        "BufferTooSmall"
    );
    let words = ok(&slides
        .spelling(&json!({ "handle": handle, "slide": slide, "language": "en-US" }).to_string()));
    assert_eq!(words["marks"], json!([]));
    let saved = ok(&slides.save(&json!({ "handle": handle }).to_string()));
    assert_eq!(saved["saved"], json!(true));
    assert_eq!(
        ok(&slides.close(&json!({ "handle": handle }).to_string()))["closed"],
        json!(true)
    );
}

#[test]
fn requests_that_do_not_parse_and_calls_before_init_are_named() {
    let dir = tempfile::tempdir().unwrap();
    let slides = slides(dir.path());
    assert_eq!(failure_kind(&slides.open("{")), "BadRequest");
    assert_eq!(failure_kind(&slides.themes(r#"{"extra":1}"#)), "BadRequest");
    assert_eq!(
        failure_kind(&with_slides(|s| s.themes("{}"))),
        "NotInitialised"
    );
}

#[test]
fn a_password_is_set_and_asked_for_over_the_bridge() {
    let dir = tempfile::tempdir().unwrap();
    let slides = slides(dir.path());
    let theme = ok(&slides.themes("{}"))["themes"][0]["name"].clone();
    let path = dir.path().join("d.pptx");
    let request = json!({ "theme": theme, "width": 720.0, "height": 405.0, "path": path });
    ok(&slides.new_deck(&request.to_string()));
    let opened = ok(&slides.open(&json!({ "path": path }).to_string()));
    let handle = opened["handle"].as_i64().unwrap();
    let set = json!({ "handle": handle, "password": "moss" });
    assert_eq!(
        ok(&slides.set_password(&set.to_string()))["protected"],
        json!(true)
    );
    ok(&slides.save(&json!({ "handle": handle }).to_string()));
    assert_eq!(
        failure_kind(&slides.open(&json!({ "path": path }).to_string())),
        "PasswordNeeded"
    );
    let right = json!({ "path": path, "password": "moss" });
    assert_eq!(
        ok(&slides.open(&right.to_string()))["protected"],
        json!(true)
    );
}

#[path = "../../kernkraft-pptx/tests/common/mod.rs"]
mod deck;

#[path = "../../kernkraft-vba/tests/support/project_file.rs"]
mod project_file;

#[test]
fn a_macro_is_listed_and_run_with_its_questions_as_strings() {
    let dir = tempfile::tempdir().unwrap();
    let slides = slides(dir.path());
    let mut builder = deck::Builder::new(vec![deck::Slide::with("")]);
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
    let opened = ok(&slides.open(&json!({ "path": builder.file() }).to_string()));
    let request = json!({ "handle": opened["handle"] }).to_string();
    assert_eq!(
        ok(&slides.macros(&request))["macros"][0]["name"],
        "Module1.Main"
    );

    let run = json!({ "handle": opened["handle"], "name": "Main" }).to_string();
    let mut asked = Vec::new();
    let answer = ok(&slides.run_macro(&run, &mut |event| {
        asked.push(event.to_owned());
        Some(if event.contains("\"input\"") {
            "{\"text\":\"Kern\"}".to_owned()
        } else {
            "{\"button\":1}".to_owned()
        })
    }));
    assert_eq!(answer["error"], serde_json::Value::Null);
    assert!(asked[1].contains("\"prompt\":\"Kern\""), "{asked:?}");
    assert_eq!(ok(&slides.stop_macro(&request))["stopping"], json!(false));
}
