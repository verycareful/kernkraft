// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Code colours and syntax errors through the plugin's commands.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{env, invoke};
use serde_json::json;

#[test]
fn language_names_a_file_and_its_check() {
    let e = env();
    let v = e.webview("main");
    let rust = invoke(&v, "code_language", json!({"path": "/w/src/main.rs"})).unwrap();
    assert_eq!(
        rust,
        json!({"id": "rust", "name": "Rust", "syntax_format": null})
    );
    let json_file = invoke(&v, "code_language", json!({"path": "package.json"})).unwrap();
    assert_eq!(json_file["syntax_format"], "json");
    let by_mime = invoke(
        &v,
        "code_language",
        json!({"path": "run", "mime": "text/x-python"}),
    )
    .unwrap();
    assert_eq!(by_mime["id"], "python");
    let none = invoke(&v, "code_language", json!({"path": "notes.unknownext"})).unwrap();
    assert_eq!(none, json!(null));
}

#[test]
fn highlight_colours_the_asked_range_in_utf16() {
    let e = env();
    let v = e.webview("main");
    // The emoji is two UTF-16 units, so the comment ends at 4 and `fn` starts at 5.
    let text = "//😀\nfn main() {}\n";
    let spans = invoke(
        &v,
        "code_highlight",
        json!({"language": "rust", "text": text, "from": 0, "to": 20}),
    )
    .unwrap();
    let spans = spans.as_array().unwrap();
    assert_eq!(spans[0], json!({"start": 0, "end": 4, "class": "comment"}));
    assert!(
        spans.contains(&json!({"start": 5, "end": 7, "class": "keyword"})),
        "{spans:?}"
    );
    let cut = invoke(
        &v,
        "code_highlight",
        json!({"language": "rust", "text": text, "from": 5, "to": 6}),
    )
    .unwrap();
    assert_eq!(cut, json!([{"start": 5, "end": 6, "class": "keyword"}]));
}

#[test]
fn check_reports_the_kind_and_the_symbol() {
    let e = env();
    let v = e.webview("main");
    let errors = invoke(
        &v,
        "code_check",
        json!({"language": "rust", "text": "fn main() { let x = 1 }\n"}),
    )
    .unwrap();
    let errors = errors.as_array().unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["kind"], "missing");
    assert_eq!(errors[0]["symbol"], ";");
    assert_eq!(errors[0]["from"], errors[0]["to"]);
    let clean = invoke(
        &v,
        "code_check",
        json!({"language": "rust", "text": "fn main() {}\n"}),
    )
    .unwrap();
    assert_eq!(clean, json!([]));
}

#[test]
fn an_unknown_language_is_refused() {
    let e = env();
    let v = e.webview("main");
    for (cmd, args) in [
        (
            "code_highlight",
            json!({"language": "klingon", "text": "x", "from": 0, "to": 1}),
        ),
        ("code_check", json!({"language": "klingon", "text": "x"})),
    ] {
        let answer = invoke(&v, cmd, args).unwrap_err();
        assert_eq!(answer["kind"], "InvalidArgument", "{cmd}: {answer}");
    }
}

#[test]
fn the_methods_answer_from_rust_too() {
    let e = env();
    let spans =
        e.kk.code_highlight("python".to_owned(), "x = 1\n".to_owned(), 0, 6)
            .unwrap();
    assert!(spans.iter().any(|s| s.class == "number"), "{spans:?}");
    let errors =
        e.kk.code_check("python".to_owned(), "def f(:\n".to_owned())
            .unwrap();
    assert!(!errors.is_empty());
}
