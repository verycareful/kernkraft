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
fn a_document_is_opened_edited_coloured_and_checked() {
    let e = env();
    let v = e.webview("main");
    // The emoji is two UTF-16 units, so the comment ends at 4 and `fn` starts at 5.
    let text = "//😀\nfn main() {}\n";
    let opened = invoke(&v, "code_open", json!({"language": "rust", "text": text})).unwrap();
    assert_eq!(opened["revision"], 0);
    let handle = &opened["handle"];
    let colours = |revision: u64, from: u32, to: u32| {
        let args = json!({"handle": handle, "revision": revision, "from": from, "to": to});
        let answer = invoke(&v, "code_highlight", args).unwrap();
        assert_eq!(answer["complete"], true);
        answer["spans"].clone()
    };
    let spans = colours(0, 0, 20);
    let spans = spans.as_array().unwrap();
    assert_eq!(spans[0], json!({"start": 0, "end": 4, "class": "comment"}));
    assert!(
        spans.contains(&json!({"start": 5, "end": 7, "class": "keyword"})),
        "{spans:?}"
    );
    let keyword = json!([{"start": 5, "end": 6, "class": "keyword"}]);
    assert_eq!(colours(0, 5, 6), keyword);
    let check = |revision: u64| {
        let args = json!({"handle": handle, "revision": revision});
        let answer = invoke(&v, "code_check", args).unwrap();
        assert_eq!(answer["complete"], true);
        answer["errors"].clone()
    };
    assert_eq!(check(0), json!([]));

    // The braces are at 15 to 17.
    let changes = json!([{"from": 16, "to": 16, "text": " let x = 1 "}]);
    let args = json!({"handle": handle, "revision": 0, "changes": changes});
    assert_eq!(invoke(&v, "code_edit", args).unwrap(), json!(1));
    let errors = check(1);
    assert_eq!(errors.as_array().unwrap().len(), 1, "{errors}");
    assert_eq!(errors[0]["kind"], "missing");
    assert_eq!(errors[0]["symbol"], ";");
    assert_eq!(errors[0]["from"], errors[0]["to"]);
    let let_keyword = json!([{"start": 17, "end": 20, "class": "keyword"}]);
    assert_eq!(colours(1, 17, 20), let_keyword);
    invoke(&v, "code_close", json!({"handle": handle})).unwrap();
}

#[test]
fn a_text_over_the_limit_is_answered_as_not_complete() {
    let e = env();
    let v = e.webview("main");
    let text = "x = 1\n".repeat(kernkraft_code::MAX_CODE_UNITS / 6 + 1);
    let opened = invoke(&v, "code_open", json!({"language": "python", "text": text})).unwrap();
    let args = json!({"handle": opened["handle"], "revision": 0, "from": 0, "to": 5});
    let colours = invoke(&v, "code_highlight", args).unwrap();
    assert_eq!(colours, json!({"spans": [], "complete": false}));
    let args = json!({"handle": opened["handle"], "revision": 0});
    let checked = invoke(&v, "code_check", args).unwrap();
    assert_eq!(checked, json!({"errors": [], "complete": false}));
}

#[test]
fn a_call_that_does_not_fit_the_document_is_refused_by_kind() {
    let e = env();
    let v = e.webview("main");
    let kind = |cmd: &str, args| invoke(&v, cmd, args).unwrap_err()["kind"].clone();
    let unknown = json!({"language": "klingon", "text": "x"});
    assert_eq!(kind("code_open", unknown), "InvalidArgument");
    let opened = invoke(&v, "code_open", json!({"language": "rust", "text": "x"})).unwrap();
    let handle = &opened["handle"];
    let late = json!({"handle": handle, "revision": 1});
    assert_eq!(kind("code_check", late), "WrongRevision");
    let outside =
        json!({"handle": handle, "revision": 0, "changes": [{"from": 0, "to": 9, "text": ""}]});
    assert_eq!(kind("code_edit", outside), "BadChange");
    invoke(&v, "code_close", json!({"handle": handle})).unwrap();
    let closed = json!({"handle": handle, "revision": 0, "from": 0, "to": 1});
    assert_eq!(kind("code_highlight", closed), "UnknownHandle");
    assert_eq!(
        kind("code_close", json!({"handle": handle})),
        "UnknownHandle"
    );
}
