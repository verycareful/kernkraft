// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Markdown rendering and syntax checks through the plugin's commands.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::{env, invoke, w};
use serde_json::json;

#[test]
fn render_reports_missing_image() {
    let e = env();
    let v = e.webview("main");
    let path = e.dir("notes").join("plan.md");
    let source = "# Plan\n\n![chart](chart.png)\n";
    let answer = invoke(
        &v,
        "markdown_render",
        json!({"path": w(&path), "source": source}),
    )
    .unwrap();

    assert!(answer["body"].as_str().unwrap().contains("<h1"), "{answer}");
    assert_eq!(answer["has_math"], false);
    let problems = answer["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{answer}");
    assert_eq!(problems[0]["kind"], "image_missing");
    assert_eq!(problems[0]["lines"], json!([3, 3]));
}

#[test]
fn render_inlines_an_image_next_to_the_file() {
    let e = env();
    let dir = e.dir("notes");
    // The smallest valid PNG header is enough: the preview only inlines it.
    fs::write(dir.join("dot.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    let path = dir.join("plan.md");
    let rendered =
        e.kk.markdown_render(w(&path), "![dot](dot.png)\n".to_owned())
            .unwrap();
    assert!(
        rendered.body.contains("data:image/png;base64,"),
        "{}",
        rendered.body
    );
    assert!(rendered.problems.is_empty(), "{:?}", rendered.problems);
}

#[test]
fn render_refuses_a_relative_path() {
    let e = env();
    let err =
        e.kk.markdown_render(w(std::path::Path::new("plan.md")), String::new())
            .unwrap_err();
    assert_eq!(err.kind, "NotAbsolute");
}

#[test]
fn render_of_a_missing_folder_is_an_io_error() {
    let e = env();
    let path = e.base.join("gone").join("plan.md");
    let err =
        e.kk.markdown_render(w(&path), "text\n".to_owned())
            .unwrap_err();
    assert_eq!(err.kind, "Io");
}

#[test]
fn syntax_offsets_are_utf16() {
    let e = env();
    let v = e.webview("main");
    // serde_json reports a trailing comma at the closing brace: byte 11,
    // UTF-16 code unit 9 (the emoji is 4 bytes and 2 code units).
    let text = "{\"😄\": 1,}";
    let answer = invoke(&v, "syntax_check", json!({"format": "json", "text": text})).unwrap();
    let diagnostics = answer.as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{answer}");
    assert_eq!(diagnostics[0]["from"], 9);
    assert_eq!(diagnostics[0]["to"], 10);
    assert!(!diagnostics[0]["message"].as_str().unwrap().is_empty());
}

#[test]
fn syntax_check_answers_nothing_for_valid_text() {
    let e = env();
    for (format, text) in [
        ("json", "{\"a\": [1, 2]}"),
        ("toml", "a = 1\n[b]\nc = \"d\"\n"),
        ("yaml", "a: 1\nb: [2, 3]\n"),
        ("xml", "<a><b/></a>"),
    ] {
        let found =
            e.kk.syntax_check(format.to_owned(), text.to_owned())
                .unwrap();
        assert!(found.is_empty(), "{format}: {found:?}");
    }
}

#[test]
fn syntax_check_refuses_an_unknown_format() {
    let e = env();
    let err =
        e.kk.syntax_check("ini".to_owned(), String::new())
            .unwrap_err();
    assert_eq!(err.kind, "InvalidArgument");
}
