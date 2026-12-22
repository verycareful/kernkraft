// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Commands through Tauri's access control, with the permission manifest the
//! plugin build files under the package name and a capability naming
//! `<package>:default`, as an application's does. A plugin whose runtime
//! name differs from its package name is refused here with "not allowed.
//! Plugin not found".

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{env, env_with_permissions, invoke};
use serde_json::json;

#[test]
fn runtime_name_is_the_package_name() {
    assert_eq!(kernkraft_tauri::PLUGIN_NAME, env!("CARGO_PKG_NAME"));
}

#[test]
fn default_permission_allows_commands() {
    let e = env();
    let v = e.webview("main");
    invoke(&v, "user_dirs", json!({})).unwrap();
    let theme = json!({
        "follow": {"colours": true, "accent": true, "fonts": true, "radius": true},
        "user": {"mode": "dark", "accent": "teal", "density": "compact"}
    });
    invoke(&v, "theme_get", theme).unwrap();
    let dir = e.dir("d");
    let same = json!({"sources": [common::w(&dir)], "dest": common::w(&dir)});
    let answer = invoke(&v, "same_filesystem", same).unwrap();
    assert_eq!(answer, json!([{"state": "checked", "same": true}]));
}

#[test]
fn same_filesystem_is_granted_by_its_own_permission() {
    let e = env_with_permissions(&["kernkraft-tauri:allow-same-filesystem"]);
    let v = e.webview("main");
    let dir = e.dir("d");
    let same = json!({"sources": [common::w(&dir)], "dest": common::w(&dir)});
    invoke(&v, "same_filesystem", same).unwrap();
    let refused = invoke(&v, "user_dirs", json!({})).unwrap_err();
    assert!(
        refused.as_str().unwrap().contains("not allowed"),
        "{refused}"
    );
}

#[test]
fn a_command_outside_the_granted_permissions_is_refused() {
    let e = env_with_permissions(&["kernkraft-tauri:allow-user-dirs"]);
    let v = e.webview("main");
    invoke(&v, "user_dirs", json!({})).unwrap();
    let refused = invoke(&v, "theme_get", json!({})).unwrap_err();
    assert!(
        refused.as_str().unwrap().contains("not allowed"),
        "{refused}"
    );
}

#[test]
fn the_default_permission_allows_the_fonts_of_a_pdf_page() {
    let e = env();
    let v = e.webview("main");

    // Allowed: it reaches the plugin, which does not know the handle.
    let answer = invoke(&v, "pdf_page_fonts", json!({ "handle": 1, "page": 1 })).unwrap_err();

    assert_eq!(answer["kind"], "UnknownHandle");
}

#[test]
fn the_default_permission_allows_markdown_and_syntax_commands() {
    let e = env();
    let v = e.webview("main");
    let path = e.dir("d").join("a.md");
    invoke(
        &v,
        "markdown_render",
        json!({"path": common::w(&path), "source": "# A\n"}),
    )
    .unwrap();
    let found = invoke(&v, "syntax_check", json!({"format": "json", "text": "[]"})).unwrap();
    assert_eq!(found, json!([]));
    for (cmd, args) in code_calls() {
        invoke(&v, cmd, args).unwrap();
    }
}

/// One call of each code command, with arguments it accepts when they are made in this order:
/// the first document an app opens has the handle 1.
fn code_calls() -> [(&'static str, serde_json::Value); 6] {
    let change = json!({"from": 3, "to": 4, "text": "b"});
    [
        ("code_language", json!({"path": "a.rs"})),
        (
            "code_open",
            json!({"language": "rust", "text": "fn a() {}"}),
        ),
        (
            "code_edit",
            json!({"handle": 1, "revision": 0, "changes": [change]}),
        ),
        (
            "code_highlight",
            json!({"handle": 1, "revision": 1, "from": 0, "to": 9}),
        ),
        ("code_check", json!({"handle": 1, "revision": 1})),
        ("code_close", json!({"handle": 1})),
    ]
}

#[test]
fn code_commands_are_granted_by_their_own_permissions() {
    let e = env_with_permissions(&[
        "kernkraft-tauri:allow-code-language",
        "kernkraft-tauri:allow-code-open",
        "kernkraft-tauri:allow-code-edit",
        "kernkraft-tauri:allow-code-highlight",
        "kernkraft-tauri:allow-code-check",
        "kernkraft-tauri:allow-code-close",
    ]);
    let v = e.webview("main");
    for (cmd, args) in code_calls() {
        invoke(&v, cmd, args).unwrap();
    }
    let refused = invoke(&v, "syntax_check", json!({"format": "json", "text": "[]"})).unwrap_err();
    assert!(
        refused.as_str().unwrap().contains("not allowed"),
        "{refused}"
    );
}

#[test]
fn code_commands_are_refused_without_their_permissions() {
    let e = env_with_permissions(&["kernkraft-tauri:allow-user-dirs"]);
    let v = e.webview("main");
    for (cmd, args) in code_calls() {
        let refused = invoke(&v, cmd, args).unwrap_err();
        assert!(
            refused.as_str().unwrap().contains("not allowed"),
            "{cmd}: {refused}"
        );
    }
}

#[test]
fn markdown_and_syntax_commands_are_granted_by_their_own_permissions() {
    let e = env_with_permissions(&[
        "kernkraft-tauri:allow-markdown-render",
        "kernkraft-tauri:allow-syntax-check",
    ]);
    let v = e.webview("main");
    let path = e.dir("d").join("a.md");
    invoke(
        &v,
        "markdown_render",
        json!({"path": common::w(&path), "source": "# A\n"}),
    )
    .unwrap();
    invoke(
        &v,
        "syntax_check",
        json!({"format": "yaml", "text": "a: 1\n"}),
    )
    .unwrap();
    let refused = invoke(&v, "user_dirs", json!({})).unwrap_err();
    assert!(
        refused.as_str().unwrap().contains("not allowed"),
        "{refused}"
    );
}

#[test]
fn markdown_and_syntax_commands_are_refused_without_their_permissions() {
    let e = env_with_permissions(&["kernkraft-tauri:allow-user-dirs"]);
    let v = e.webview("main");
    let path = e.dir("d").join("a.md");
    for (cmd, args) in [
        (
            "markdown_render",
            json!({"path": common::w(&path), "source": ""}),
        ),
        ("syntax_check", json!({"format": "json", "text": "[]"})),
    ] {
        let refused = invoke(&v, cmd, args).unwrap_err();
        assert!(
            refused.as_str().unwrap().contains("not allowed"),
            "{cmd}: {refused}"
        );
    }
}
