// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Code colours and syntax errors through the string layer the exports wrap.

mod common;

use common::{failure_kind, ok};
use kernkraft_jni::code::{check, highlight, language};
use serde_json::json;

#[test]
fn language_names_a_file_and_its_check() {
    let answer = ok(&language(
        &json!({ "path": "app/build.gradle.kts" }).to_string(),
    ));
    assert_eq!(answer["language"]["id"], "kotlin");
    assert_eq!(answer["language"]["syntax_format"], json!(null));
    let toml = ok(&language(&json!({ "path": "Cargo.toml" }).to_string()));
    assert_eq!(toml["language"]["syntax_format"], "toml");
    let by_mime = ok(&language(
        &json!({ "path": "content://x/42", "mime": "text/x-python" }).to_string(),
    ));
    assert_eq!(by_mime["language"]["id"], "python");
    let none = ok(&language(&json!({ "path": "a.unknownext" }).to_string()));
    assert_eq!(none["language"], json!(null));
}

#[test]
fn highlight_counts_utf16_as_kotlin_does() {
    // The emoji is two UTF-16 units: the comment ends at 4 and `fun` starts at 5.
    let text = "//\u{1F604}\nfun main() {}\n";
    let answer = ok(&highlight(
        &json!({ "language": "kotlin", "text": text, "from": 0, "to": 20 }).to_string(),
    ));
    let spans = answer["spans"].as_array().unwrap();
    assert_eq!(
        spans[0],
        json!({ "start": 0, "end": 4, "class": "comment" })
    );
    assert!(
        spans.contains(&json!({ "start": 5, "end": 8, "class": "keyword" })),
        "{spans:?}"
    );
}

#[test]
fn check_reports_the_kind_and_the_symbol() {
    let answer = ok(&check(
        &json!({ "language": "rust", "text": "fn main() { let x = 1 }\n" }).to_string(),
    ));
    let errors = answer["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["kind"], "missing");
    assert_eq!(errors[0]["symbol"], ";");
    let clean = ok(&check(
        &json!({ "language": "rust", "text": "fn main() {}\n" }).to_string(),
    ));
    assert_eq!(clean["errors"], json!([]));
}

#[test]
fn a_bad_request_is_refused() {
    for answer in [
        highlight(&json!({ "language": "klingon", "text": "x", "from": 0, "to": 1 }).to_string()),
        check(&json!({ "language": "klingon", "text": "x" }).to_string()),
        check(&json!({ "language": "rust" }).to_string()),
        language(&json!({ "path": "a.rs", "extra": 1 }).to_string()),
    ] {
        assert_eq!(failure_kind(&answer), "BadRequest", "{answer}");
    }
}
