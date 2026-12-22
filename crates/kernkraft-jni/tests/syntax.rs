// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Syntax checks through the string layer the export wraps.

mod common;

use common::{failure_kind, ok, parse};
use kernkraft_jni::guard::run;
use kernkraft_jni::syntax::check;
use kernkraft_pdf_engine::Fields;
use serde::Deserialize;
use serde_json::json;

fn diagnostics(format: &str, text: &str) -> serde_json::Value {
    ok(&check(
        &json!({ "format": format, "text": text }).to_string(),
    ))["diagnostics"]
        .clone()
}

#[test]
fn valid_text_has_no_diagnostic() {
    assert_eq!(diagnostics("json", "{\"a\": [1, 2]}\n"), json!([]));
    assert_eq!(diagnostics("toml", "a = 1\n[b]\nc = \"d\"\n"), json!([]));
    assert_eq!(diagnostics("yaml", "a: 1\nb: [2, 3]\n"), json!([]));
    assert_eq!(diagnostics("xml", "<a><b/></a>\n"), json!([]));
}

#[test]
fn each_format_reports_its_first_error() {
    for (format, text) in [
        ("json", "{\"a\": 1,, \"b\": 2}"),
        ("toml", "a = \n"),
        ("yaml", "a: [1, 2\n"),
        ("xml", "<a><b></a>"),
    ] {
        let found = diagnostics(format, text);
        let list = found.as_array().unwrap();
        assert_eq!(list.len(), 1, "{format}: {found}");
        assert!(!list[0]["message"].as_str().unwrap().is_empty(), "{format}");
        assert!(
            list[0]["from"].as_u64() <= list[0]["to"].as_u64(),
            "{format}"
        );
    }
}

#[test]
fn offsets_count_utf16_code_units_as_kotlin_does() {
    // JSON: the second comma is the error. Before it, counted in UTF-16:
    // [ 0, quote 1, the emoji 2 and 3 (4 bytes in UTF-8), e with acute 4
    // (2 bytes), quote 5, the first comma 6; so the second is unit 7.
    let text = "[\"\u{1F604}\u{e9}\",,1]";
    let found = diagnostics("json", text);
    let units: Vec<u16> = text.encode_utf16().collect();
    let from = usize::try_from(found[0]["from"].as_u64().unwrap()).unwrap();
    let to = usize::try_from(found[0]["to"].as_u64().unwrap()).unwrap();
    assert_eq!(
        String::from_utf16(&units[from..to]).unwrap(),
        ",",
        "{found}"
    );
    assert_eq!((from, to), (7, 8));
}

#[test]
fn bad_request_is_failure() {
    for request in [
        r#"{"format": "json", "text": 3}"#.to_owned(),
        r#"{"format": "ini", "text": "a"}"#.to_owned(),
        r#"{"text": "a"}"#.to_owned(),
        "not json".to_owned(),
        json!({ "format": "json", "text": "1", "unknown": 1 }).to_string(),
    ] {
        assert_eq!(failure_kind(&check(&request)), "BadRequest", "{request}");
    }
}

#[derive(Deserialize)]
struct Shaped {
    #[allow(dead_code)]
    format: String,
}

#[test]
fn panic_is_caught() {
    // The checkers never panic on any input; the net under them is the one
    // every export shares, driven here with a request of the same shape.
    let answer = run(r#"{"format": "json"}"#, |_: Shaped| -> Result<Fields, _> {
        panic!("check broke")
    });

    assert_eq!(failure_kind(&answer), "Panic");
    assert_eq!(parse(&answer)["message"], "check broke");
}
