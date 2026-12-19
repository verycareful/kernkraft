// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Markdown rendering through the string layer the export wraps.

mod common;

use std::fs;

use common::{failure_kind, ok, parse};
use kernkraft_jni::guard::run;
use kernkraft_jni::markdown::render;
use kernkraft_pdf_engine::Fields;
use serde::Deserialize;
use serde_json::{json, Value};

#[test]
fn render_ok() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("there.md"), "# There\n").unwrap();
    let source = "# Title\n\n$x^2$\n\n```rust\nfn main() {}\n```\n\n\
                  [there](there.md) [gone](gone.md)\n\n![missing](missing.png)\n";
    let request = json!({ "source": source, "baseDir": dir.path() });

    let answer = ok(&render(&request.to_string()));

    assert!(answer["body"].as_str().unwrap().contains("<h1"), "{answer}");
    assert_eq!(answer["hasMath"], true);
    assert_eq!(answer["hasCode"], true);
    assert_eq!(answer["hasMermaid"], false);
    let kinds: Vec<&str> = answer["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["link_missing_file", "image_missing"], "{answer}");
    assert_eq!(answer["problems"][0]["lines"], json!([9, 9]));
    assert!(!answer["problems"][0]["message"]
        .as_str()
        .unwrap()
        .is_empty());
}

#[test]
fn render_without_a_folder_reports_relative_images_missing() {
    for request in [
        json!({ "source": "![a](a.png)\n", "baseDir": null }),
        json!({ "source": "![a](a.png)\n" }),
    ] {
        let answer = ok(&render(&request.to_string()));
        assert_eq!(answer["problems"][0]["kind"], "image_missing", "{answer}");
    }
}

#[test]
fn bad_request_is_failure() {
    for request in [
        r#"{"source": 3}"#.to_owned(),
        "not json".to_owned(),
        json!({ "source": "a", "unknown": 1 }).to_string(),
        json!({ "source": "a", "baseDir": "relative/dir" }).to_string(),
    ] {
        assert_eq!(failure_kind(&render(&request)), "BadRequest", "{request}");
    }
}

#[test]
fn a_missing_folder_is_an_io_failure_with_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("gone");
    let request = json!({ "source": "text\n", "baseDir": gone });

    let answer = parse(&render(&request.to_string()));

    assert_eq!(answer["ok"], Value::Bool(false));
    assert_eq!(answer["kind"], "Io");
    assert_eq!(answer["path"], json!(gone));
}

#[derive(Deserialize)]
struct Shaped {
    #[allow(dead_code)]
    source: String,
}

#[test]
fn panic_is_caught() {
    // The renderer never panics on any input; the net under it is the one
    // every export shares, driven here with a request of the same shape.
    let answer = run(r#"{"source": "x"}"#, |_: Shaped| -> Result<Fields, _> {
        panic!("render broke")
    });

    assert_eq!(failure_kind(&answer), "Panic");
    assert_eq!(parse(&answer)["message"], "render broke");
}
