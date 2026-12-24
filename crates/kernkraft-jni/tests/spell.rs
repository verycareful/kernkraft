// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Spelling through the string layer the exports wrap.

mod common;

use common::{failure_kind, ok};
use kernkraft_jni::spell::Spelling;
use serde_json::json;

#[test]
fn words_are_checked_suggested_and_added() {
    let spelling = Spelling::new();
    let check = json!({ "text": "a kernkraft teh", "language": "en-US" }).to_string();
    let words = ok(&spelling.check(&check))["words"].clone();
    assert_eq!(
        words,
        json!([
            { "from": 2, "to": 11, "word": "kernkraft" },
            { "from": 12, "to": 15, "word": "teh" },
        ])
    );
    let suggested =
        ok(&spelling
            .suggest(&json!({ "word": "teh", "language": "en-US", "most": 5 }).to_string()));
    let suggested = suggested["suggestions"].as_array().unwrap().clone();
    assert!(suggested.contains(&json!("the")), "{suggested:?}");
    ok(&spelling.set_words(r#"{"words":["kernkraft"]}"#));
    let words = ok(&spelling.check(&check))["words"].clone();
    assert_eq!(words.as_array().unwrap().len(), 1);
    // The words stay when the dictionaries change.
    let changed = ok(&spelling.set_dictionaries(r#"{"files":["/none/at/all.dic"]}"#));
    assert_eq!(changed["problems"].as_array().unwrap().len(), 1);
    let words = ok(&spelling.check(&check))["words"].clone();
    assert_eq!(words.as_array().unwrap().len(), 1);
}

#[test]
fn a_language_with_no_dictionary_is_named() {
    let spelling = Spelling::new();
    let check = json!({ "text": "x", "language": "tlh" }).to_string();
    assert_eq!(failure_kind(&spelling.check(&check)), "NoDictionary");
    let tags = ok(&spelling.languages("{}"))["languages"].clone();
    assert!(tags.as_array().unwrap().len() >= 2, "{tags}");
}
