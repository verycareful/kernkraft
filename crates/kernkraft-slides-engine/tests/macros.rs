// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A deck's macros as an app lists, runs and stops them.

#![allow(clippy::unwrap_used)]

#[path = "../../kernkraft-pptx/tests/common/mod.rs"]
mod common;

#[path = "../../kernkraft-vba/tests/support/project_file.rs"]
mod project_file;

use std::path::PathBuf;

use common::{shape, xfrm, Builder, Slide};
use kernkraft_slides_engine::{
    Engine, HandleRequest, MacroShape, Memory, OpenRequest, RunMacroRequest, ShowRequest,
    SlideRequest,
};
use project_file::file;
use serde_json::{json, Map, Value};

const SOURCE: &str = "Attribute VB_Name = \"Module1\"\r\n\
    Sub Ask()\r\n\
    ActivePresentation.Slides(1).Shapes(1).TextFrame.TextRange.Text = InputBox(\"Name?\")\r\n\
    MsgBox \"Done\"\r\n\
    End Sub\r\n\
    Sub Fail()\r\n\
    ActivePresentation.Slides(1).Shapes(1).TextFrame.TextRange.Text = \"half\"\r\n\
    Shell \"calc\"\r\n\
    End Sub\r\n\
    Sub Forever()\r\n\
    MsgBox \"go\"\r\n\
    Do\r\n\
    Loop\r\n\
    End Sub\r\n\
    Sub Move(clicked As Shape)\r\n\
    Debug.Print clicked.Name\r\n\
    SlideShowWindows(1).View.GotoSlide 2\r\n\
    End Sub\r\n";

fn engine() -> Engine {
    Engine::new(PathBuf::from("/dev/null/painter"), Memory::default())
}

/// A deck of two slides with a box on the first and, unless `plain`, the
/// macros above.
fn opened(engine: &Engine, plain: bool) -> i64 {
    open_answer(engine, plain)["handle"].as_i64().unwrap()
}

/// What opening that deck answers.
fn open_answer(engine: &Engine, plain: bool) -> Map<String, Value> {
    let words = shape(2, "", &xfrm(100, 100, 300, 50), "before");
    let mut builder = Builder::new(vec![Slide::with(&words), Slide::with("")]);
    if !plain {
        builder.parts.push((
            "ppt/vbaProject.bin".to_owned(),
            file(&[("Module1", true, SOURCE)]),
        ));
        builder.presentation_rels.push((
            "rId9".to_owned(),
            "http://schemas.microsoft.com/office/2006/relationships/vbaProject".to_owned(),
            "vbaProject.bin".to_owned(),
        ));
    }
    engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap()
}

fn request(handle: i64, name: &str) -> RunMacroRequest {
    RunMacroRequest {
        handle,
        name: name.to_owned(),
        shape: None,
        slide: None,
    }
}

fn text(engine: &Engine, handle: i64) -> String {
    let answer = Value::Object(engine.text(SlideRequest { handle, slide: 256 }).unwrap());
    answer.to_string()
}

fn types(events: &[Value]) -> Vec<&str> {
    events.iter().map(|e| e["type"].as_str().unwrap()).collect()
}

#[test]
fn the_open_answer_says_whether_a_deck_holds_macros() {
    let engine = engine();
    assert_eq!(open_answer(&engine, false)["macros"], true);
    assert_eq!(open_answer(&engine, true)["macros"], false);
}

#[test]
fn macros_are_listed_with_their_code_and_notices() {
    let engine = engine();
    let handle = opened(&engine, false);
    let found = Value::Object(engine.macros(HandleRequest { handle }).unwrap());
    assert_eq!(found["modules"][0]["name"], "Module1");
    assert!(found["modules"][0]["source"]
        .as_str()
        .unwrap()
        .contains("Sub Ask()"));
    let names: Vec<&str> = found["macros"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Module1.Ask",
            "Module1.Fail",
            "Module1.Forever",
            "Module1.Move"
        ]
    );
    assert_eq!(found["macros"][3]["takesShape"], true);
    assert_eq!(
        found["notices"],
        json!([{ "kind": "refused", "module": "Module1", "line": 8, "name": "Shell" }])
    );

    let plain = opened(&engine, true);
    let found = Value::Object(engine.macros(HandleRequest { handle: plain }).unwrap());
    assert_eq!(found["macros"], json!([]));
    let refused = engine.run_macro(request(plain, "Ask"), &mut |_: Value| Value::Null);
    assert_eq!(refused.unwrap_err().kind, "NoMacros");
}

#[test]
fn a_run_asks_the_screen_and_tells_it_what_to_draw() {
    let engine = engine();
    let handle = opened(&engine, false);
    let mut events = Vec::new();
    let mut while_running = Vec::new();
    let mut screen = |event: Value| {
        events.push(event.clone());
        match event["type"].as_str() {
            Some("input") => json!({ "text": "Kern" }),
            Some("message") => {
                // The deck can be drawn, and takes no other change.
                while_running.push(engine.undo(HandleRequest { handle }).unwrap_err().kind);
                while_running.push(
                    engine
                        .run_macro(request(handle, "Ask"), &mut |_: Value| Value::Null)
                        .unwrap_err()
                        .kind,
                );
                assert!(text(&engine, handle).contains("Kern"));
                json!({ "button": 1 })
            }
            _ => Value::Null,
        }
    };
    let answer = Value::Object(
        engine
            .run_macro(request(handle, "Ask"), &mut screen)
            .unwrap(),
    );
    assert_eq!(types(&events), ["input", "changed", "message"]);
    assert_eq!(events[0]["prompt"], "Name?");
    assert_eq!(events[1]["layers"][0]["slide"], 256);
    assert_eq!(events[1]["caret"], Value::Null);
    assert_eq!(while_running, ["MacroRunning", "MacroRunning"]);
    assert_eq!(answer["error"], Value::Null);
    assert_eq!(answer["kept"], true);
    assert_eq!(answer["undo"], "macro");
    engine.undo(HandleRequest { handle }).unwrap();
    assert!(text(&engine, handle).contains("before"));
}

#[test]
fn a_failed_run_is_taken_back_where_the_user_says_so() {
    let engine = engine();
    let handle = opened(&engine, false);
    let mut asked = Value::Null;
    let mut screen = |event: Value| {
        if event["type"] == "keep" {
            asked = event["error"].clone();
        }
        json!({ "keep": false })
    };
    let answer = Value::Object(
        engine
            .run_macro(request(handle, "Fail"), &mut screen)
            .unwrap(),
    );
    assert_eq!(asked["kind"], "refused");
    assert!(asked["name"]
        .as_str()
        .unwrap()
        .eq_ignore_ascii_case("shell"));
    assert_eq!(asked["line"], 8);
    assert_eq!(answer["error"], asked);
    assert_eq!(answer["kept"], false);
    assert_eq!(answer["undo"], Value::Null);
    assert!(text(&engine, handle).contains("before"));
}

#[test]
fn a_running_macro_is_stopped() {
    let engine = engine();
    let handle = opened(&engine, false);
    let mut screen = |_: Value| {
        let stopping = engine.stop_macro(HandleRequest { handle });
        assert_eq!(stopping["stopping"], true);
        json!({ "button": 1 })
    };
    let answer = Value::Object(
        engine
            .run_macro(request(handle, "Forever"), &mut screen)
            .unwrap(),
    );
    assert_eq!(answer["error"]["kind"], "stopped");
    assert_eq!(
        engine.stop_macro(HandleRequest { handle })["stopping"],
        false
    );

    // A box left unanswered stops it too.
    let answer = Value::Object(
        engine
            .run_macro(request(handle, "Forever"), &mut |_: Value| Value::Null)
            .unwrap(),
    );
    assert_ne!(answer["error"], Value::Null);
}

#[test]
fn a_macro_is_given_the_clicked_shape_and_moves_the_show() {
    let engine = engine();
    let handle = opened(&engine, false);
    let start: ShowRequest =
        serde_json::from_value(json!({ "handle": handle, "op": { "type": "start" } })).unwrap();
    engine.show(start).unwrap();
    let mut events = Vec::new();
    let mut screen = |event: Value| {
        events.push(event);
        Value::Null
    };
    let mut clicked = request(handle, "Move");
    clicked.shape = Some(MacroShape {
        slide: 256,
        shape: 2,
    });
    let answer = Value::Object(engine.run_macro(clicked, &mut screen).unwrap());
    assert_eq!(answer["error"], Value::Null);
    assert_eq!(types(&events), ["print", "show"]);
    assert_eq!(events[0]["line"], "Shape 2");
    assert_eq!(events[1]["slide"], 257);
    assert_eq!(events[1]["move"]["type"], "slide");
}

const CLICKED: &str = "Attribute VB_Name = \"Slide1\"\r\n\
    Private Sub CommandButton1_Click()\r\n\
    Label1.Caption = \"Hello, \" & TextBox1.Text\r\n\
    End Sub\r\n";

#[test]
fn a_buttons_click_in_a_show_asks_for_its_handler_and_a_run_of_it_changes_the_slide() {
    let engine = engine();
    let mut builder = common::controls::deck();
    builder.parts.push((
        "ppt/vbaProject.bin".to_owned(),
        file(&[("Slide1", false, CLICKED)]),
    ));
    builder.presentation_rels.push((
        "rId9".to_owned(),
        "http://schemas.microsoft.com/office/2006/relationships/vbaProject".to_owned(),
        "vbaProject.bin".to_owned(),
    ));
    let opened = engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let show = |op: Value| {
        let request: ShowRequest =
            serde_json::from_value(json!({ "handle": handle, "op": op })).unwrap();
        Value::Object(engine.show(request).unwrap())
    };
    let clicked = |shape: u32| {
        show(json!({ "type": "click", "origin": "slide", "shape": shape }))["move"].clone()
    };
    let slide = || Value::Object(engine.slide(SlideRequest { handle, slide: 256 }).unwrap());
    assert_eq!(slide()["controls"][1]["kind"], "textBox");
    assert_eq!(slide()["layers"][2]["kind"], "control");

    show(json!({ "type": "start" }));
    // A click on the label or the text box leaves the show where it is.
    assert_eq!(clicked(4), json!({ "type": "stay" }));
    assert_eq!(clicked(5), json!({ "type": "stay" }));
    assert_eq!(
        clicked(6),
        json!({ "type": "refused", "why": "macro", "macro": "Slide1.CommandButton1_Click" })
    );
    // Nothing ran by the click: the run is what the user agrees to.
    assert_eq!(slide()["controls"][0]["caption"], "Label1");
    let answer = engine
        .run_macro(
            request(handle, "Slide1.CommandButton1_Click"),
            &mut |_: Value| Value::Null,
        )
        .unwrap();
    assert_eq!(answer["error"], Value::Null);
    assert_eq!(slide()["controls"][0]["caption"], "Hello, ");
}
