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

fn get(uri: &str) -> tauri::http::Response<std::borrow::Cow<'static, [u8]>> {
    let request = tauri::http::Request::get(uri).body(Vec::new()).unwrap();
    kernkraft_tauri::preview_response(&request)
}

fn header<'a>(
    response: &'a tauri::http::Response<std::borrow::Cow<'static, [u8]>>,
    name: &str,
) -> &'a str {
    response.headers()[name].to_str().unwrap()
}

#[test]
fn scheme_serves_bundle_with_csp() {
    assert_eq!(kernkraft_tauri::PREVIEW_SCHEME, "kern-preview");
    let page = get("kern-preview://localhost/preview.html");
    assert_eq!(page.status(), 200);
    assert_eq!(header(&page, "content-type"), "text/html; charset=utf-8");
    assert_eq!(
        header(&page, "content-security-policy"),
        "default-src 'none'; script-src kern-preview:; style-src kern-preview: 'unsafe-inline'; \
         font-src kern-preview:; img-src data:; frame-src 'none'; form-action 'none'; base-uri 'none'"
    );
    assert_eq!(header(&page, "x-content-type-options"), "nosniff");
    let (bytes, _) = kernkraft_markdown::bundle_file("preview.html").unwrap();
    assert_eq!(page.body().as_ref(), bytes);

    // Every bundle file is reachable by its name.
    for name in kernkraft_markdown::bundle_files() {
        let response = get(&format!("kern-preview://localhost/{name}"));
        assert_eq!(response.status(), 200, "{name}");
        assert!(!response.body().is_empty(), "{name}");
    }
    let font = kernkraft_markdown::bundle_files()
        .find(|n| n.ends_with(".woff2"))
        .unwrap();
    let response = get(&format!("kern-preview://localhost/{font}"));
    assert_eq!(header(&response, "content-type"), "font/woff2");
}

#[test]
fn scheme_refuses_traversal() {
    for uri in [
        "kern-preview://localhost/../Cargo.toml",
        "kern-preview://localhost/katex/../../Cargo.toml",
        "kern-preview://localhost/%2e%2e/Cargo.toml",
        "kern-preview://localhost/%2E%2E%2FCargo.toml",
        "kern-preview://localhost//etc/passwd",
        "kern-preview://localhost/etc/passwd",
        "kern-preview://localhost/",
        "kern-preview://localhost/README.md",
        "kern-preview://localhost/preview.test.mjs",
    ] {
        let response = get(uri);
        assert_eq!(response.status(), 404, "{uri}");
        assert!(response.body().is_empty(), "{uri}");
        assert!(
            response.headers().contains_key("content-security-policy"),
            "{uri}"
        );
    }
}

#[test]
fn scheme_answers_only_its_host_and_reads() {
    assert_eq!(get("kern-preview://example.com/preview.html").status(), 404);
    let post = tauri::http::Request::post("kern-preview://localhost/preview.html")
        .body(Vec::new())
        .unwrap();
    assert_eq!(kernkraft_tauri::preview_response(&post).status(), 405);
    let head = tauri::http::Request::head("kern-preview://localhost/preview.html")
        .body(Vec::new())
        .unwrap();
    let response = kernkraft_tauri::preview_response(&head);
    assert_eq!(response.status(), 200);
    assert!(response.body().is_empty());
}
