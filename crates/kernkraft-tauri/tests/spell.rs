// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Spelling over the plugin's commands.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

#[path = "../../kernkraft-pptx/tests/common/mod.rs"]
mod deck;

use common::{env, invoke};
use deck::{shape, xfrm, Builder, Slide};
use serde_json::json;

#[test]
fn places_are_counted_as_javascript_counts_them() {
    let e = env();
    let window = e.webview("main");
    // The emoji is two UTF-16 units, so the first wrong word starts at 3.
    let args = json!({ "text": "\u{1F600} teh cat adn", "language": "en-US", "markdown": false });
    let found = invoke(&window, "spell_check", args).unwrap();
    assert_eq!(
        found,
        json!([
            { "from": 3, "to": 6, "word": "teh" },
            { "from": 11, "to": 14, "word": "adn" },
        ])
    );
}

#[test]
fn code_in_markdown_is_not_checked_and_an_added_word_is_known() {
    let e = env();
    let window = e.webview("main");
    let args = json!({ "text": "`adn` kernkraft", "language": "en-GB", "markdown": true });
    let found = invoke(&window, "spell_check", args.clone()).unwrap();
    assert_eq!(found, json!([{ "from": 6, "to": 15, "word": "kernkraft" }]));
    invoke(
        &window,
        "spell_set_words",
        json!({ "words": ["kernkraft"] }),
    )
    .unwrap();
    let found = invoke(&window, "spell_check", args).unwrap();
    assert_eq!(found, json!([]));
}

#[test]
fn a_language_with_no_dictionary_is_named() {
    let e = env();
    let window = e.webview("main");
    let args = json!({ "text": "Wort", "language": "de-DE", "markdown": false });
    let refused = invoke(&window, "spell_check", args).unwrap_err();
    assert_eq!(refused["kind"], "NoDictionary");
    let listed = invoke(&window, "spell_languages", json!({})).unwrap();
    assert_eq!(
        listed["languages"],
        json!([{ "tag": "en-US", "path": null }, { "tag": "en-GB", "path": null }])
    );
    let args = json!({ "word": "teh", "language": "en-US", "most": 1 });
    let meant = invoke(&window, "spell_suggest", args).unwrap();
    assert_eq!(meant.as_array().unwrap().len(), 1);
}

#[test]
fn a_slides_words_are_marked_over_the_commands() {
    let e = env();
    let window = e.webview("main");
    let words = shape(2, "", &xfrm(10, 10, 300, 50), "teh slide");
    let path = Builder::new(vec![Slide::with(&words)]).file();
    let args = json!({ "path": kernkraft_tauri::WirePath::from(&path) });
    let opened = invoke(&window, "slides_open", args).unwrap();
    let request = json!({ "request": {
        "handle": opened["handle"], "slide": 256, "language": "en-US"
    } });
    let marked = invoke(&window, "slides_spelling", request).unwrap();
    assert_eq!(marked["marks"][0]["word"], "teh");
    assert_eq!(marked["marks"][0]["to"]["offset"], 3);
}
