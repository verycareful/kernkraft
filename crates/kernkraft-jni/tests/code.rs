// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Code colours and syntax errors through the string layer the exports wrap.

mod common;

use common::{failure_kind, ok};
use kernkraft_jni::code::{check, close, edit, highlight, language, open};
use serde_json::{json, Value};

/// The handle of `text`, opened.
fn opened(language: &str, text: &str) -> Value {
    let answer = ok(&open(
        &json!({ "language": language, "text": text }).to_string(),
    ));
    assert_eq!(answer["revision"], 0);
    answer["handle"].clone()
}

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

#[cfg(feature = "grammars")]
#[test]
fn highlight_counts_utf16_as_kotlin_does() {
    // The emoji is two UTF-16 units: the comment ends at 4 and `fun` starts at 5.
    let handle = opened("kotlin", "//\u{1F604}\nfun main() {}\n");
    let answer = ok(&highlight(
        &json!({ "handle": handle, "revision": 0, "from": 0, "to": 20 }).to_string(),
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

#[cfg(feature = "grammars")]
#[test]
fn an_edit_makes_a_new_revision_to_ask_about() {
    let handle = opened("rust", "fn main() {}\n");
    let errors = |revision: u64| {
        let request = json!({ "handle": handle, "revision": revision });
        ok(&check(&request.to_string()))["errors"].clone()
    };
    assert_eq!(errors(0), json!([]));
    let changes = json!([{ "from": 11, "to": 11, "text": " let x = 1 " }]);
    let request = json!({ "handle": handle, "revision": 0, "changes": changes });
    assert_eq!(ok(&edit(&request.to_string()))["revision"], 1);
    let errors = errors(1);
    assert_eq!(errors.as_array().unwrap().len(), 1, "{errors}");
    assert_eq!(errors[0]["kind"], "missing");
    assert_eq!(errors[0]["symbol"], ";");
    ok(&close(&json!({ "handle": handle }).to_string()));
}

/// JSON is coloured with or without the grammars.
#[test]
fn an_answer_says_whether_it_is_complete() {
    let ask = |text: &str| {
        let handle = opened("json", text);
        let range = json!({ "handle": handle, "revision": 0, "from": 0, "to": 3 });
        let answer = ok(&highlight(&range.to_string()));
        let checked = ok(&check(
            &json!({ "handle": handle, "revision": 0 }).to_string(),
        ));
        // Not a language `check` reads, so nothing of it is left unread.
        assert_eq!(checked["complete"], true);
        ok(&close(&json!({ "handle": handle }).to_string()));
        answer["complete"].clone()
    };
    assert_eq!(ask("[1]"), true);
    let over = "[1]\n".repeat(kernkraft_code::MAX_CODE_UNITS / 4 + 1);
    assert_eq!(ask(&over), false);
}

#[test]
fn a_bad_request_is_refused() {
    let handle = opened("rust", "x");
    let outside = json!([{ "from": 0, "to": 9, "text": "" }]);
    for (answer, kind) in [
        (
            open(&json!({ "language": "klingon", "text": "x" }).to_string()),
            "BadRequest",
        ),
        (
            open(&json!({ "language": "rust" }).to_string()),
            "BadRequest",
        ),
        (
            language(&json!({ "path": "a.rs", "extra": 1 }).to_string()),
            "BadRequest",
        ),
        (
            check(&json!({ "handle": handle, "revision": 1 }).to_string()),
            "WrongRevision",
        ),
        (
            edit(&json!({ "handle": handle, "revision": 0, "changes": outside }).to_string()),
            "BadChange",
        ),
        (close(&json!({ "handle": -1 }).to_string()), "UnknownHandle"),
    ] {
        assert_eq!(failure_kind(&answer), kind, "{answer}");
    }
}

/// Built without the grammars, a language they read opens and is edited all the same.
#[cfg(not(feature = "grammars"))]
#[test]
fn a_language_without_its_grammar_is_plain() {
    let handle = opened("rust", "fn main() { let x = 1 }\n");
    let range = json!({ "handle": handle, "revision": 0, "from": 0, "to": 24 });
    assert_eq!(ok(&highlight(&range.to_string()))["spans"], json!([]));
    let request = json!({ "handle": handle, "revision": 0 });
    assert_eq!(ok(&check(&request.to_string()))["errors"], json!([]));
    let handle = opened("json", "[1]");
    let range = json!({ "handle": handle, "revision": 0, "from": 0, "to": 3 });
    let answer = ok(&highlight(&range.to_string()));
    assert!(answer["spans"]
        .as_array()
        .unwrap()
        .contains(&json!({ "start": 1, "end": 2, "class": "number" })));
}
