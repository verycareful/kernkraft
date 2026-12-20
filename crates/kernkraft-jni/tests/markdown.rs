// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Markdown rendering through the string layer the export wraps.

mod common;

use std::fs;

use common::{failure_kind, ok, parse};
use kernkraft_jni::guard::run;
use kernkraft_jni::markdown::{render, spans};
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

#[test]
fn spans_count_utf16_code_units_and_name_their_kinds() {
    // The emoji is 2 units in UTF-16 and 4 bytes in UTF-8: the emphasis
    // after it starts at unit 5 (# 0, space 1, emoji 2 and 3, space 4).
    let source = "# \u{1F600} *e*\n\n- [x] **b**\n";
    let answer = ok(&spans(&json!({ "source": source }).to_string()));
    let list = answer["spans"].as_array().unwrap();
    let units: Vec<u16> = source.encode_utf16().collect();
    let found: Vec<(String, &str)> = list
        .iter()
        .map(|s| {
            let start = usize::try_from(s["start"].as_u64().unwrap()).unwrap();
            let end = usize::try_from(s["end"].as_u64().unwrap()).unwrap();
            (
                String::from_utf16(&units[start..end]).unwrap(),
                s["kind"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(found.contains(&("*e*".to_owned(), "emphasis")), "{found:?}");
    assert!(
        found.contains(&("- [x]".to_owned(), "list_marker")),
        "{found:?}"
    );
    assert!(found.contains(&("**b**".to_owned(), "strong")), "{found:?}");
    let emphasis = list.iter().find(|s| s["kind"] == "emphasis").unwrap();
    assert_eq!(emphasis["start"], 5);
}

#[test]
fn bad_spans_request_is_failure() {
    for request in [r#"{"source": 3}"#, r#"{}"#, r#"{"source": "a", "x": 1}"#] {
        assert_eq!(failure_kind(&spans(request)), "BadRequest", "{request}");
    }
}
