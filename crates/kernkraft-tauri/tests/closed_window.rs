// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A document whose window closes while the document is being opened does not stay open.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;

use common::{env, invoke, Env};
use serde_json::{json, Value};

/// The handle `cmd` answers when the window that sent it has closed by the time it ends: Tauri
/// has then dropped the window's webviews.
fn opened_by_a_closed_window(e: &Env, cmd: &str, args: Value) -> i64 {
    let window = e.webview("main");
    window.as_ref().close().unwrap();
    let opened = invoke(&window, cmd, args).unwrap();
    opened["handle"].as_i64().unwrap()
}

#[test]
fn a_code_document_is_closed_again() {
    let e = env();
    let args = json!({"language": "rust", "text": "fn a() {}\n"});
    let handle = opened_by_a_closed_window(&e, "code_open", args);
    assert_eq!(
        e.kk.code_check(handle, 0).unwrap_err().kind,
        "UnknownHandle"
    );
}

#[test]
fn a_pdf_is_closed_again() {
    let e = env();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf");
    let args = json!({"path": kernkraft_tauri::WirePath::from(&sample)});
    let handle = opened_by_a_closed_window(&e, "pdf_open", args);
    assert!(e.kk.pdf_page_info(handle, 1).is_err());
}
