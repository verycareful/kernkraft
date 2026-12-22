// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The crate built without its tree-sitter grammars
//! (`cargo test -p kernkraft-code --no-default-features`): the languages they read open as
//! plain text and report no errors, and every other language keeps its colours.

#![cfg(not(feature = "grammars"))]
#![allow(clippy::unwrap_used)]

mod common;

use common::{check, highlight, open};
use kernkraft_code::{language_for, languages, Change, Class};

#[test]
fn a_language_of_the_grammars_opens_as_plain_text() {
    let language = language_for("main.rs", None).unwrap().id;
    let mut document = open(language, "fn main() { let x = 1 }\n");
    let change = Change {
        from: 0,
        to: 2,
        text: "pub fn".to_owned(),
    };
    assert_eq!(document.edit(0, &[change]), Ok(1));
    assert_eq!(document.text(), "pub fn main() { let x = 1 }\n");
    let colours = document.highlight(1, 0, 28).unwrap();
    assert!(colours.spans.is_empty() && colours.complete);
    let checked = document.check(1).unwrap();
    assert!(checked.errors.is_empty() && checked.complete);
}

#[test]
fn the_other_languages_keep_their_colours() {
    for (language, text, class) in [
        ("json", "{\"a\": 1}\n", Class::Number),
        ("markdown", "# Title\n", Class::Heading),
        ("scala", "val x = 1 // note\n", Class::Comment),
        ("powershell", "# note\n", Class::Comment),
    ] {
        let spans = highlight(language, text, 0, text.len());
        assert!(
            spans.iter().any(|s| s.class == class),
            "{language}: {spans:?}"
        );
    }
}

#[test]
fn no_language_reports_errors() {
    for language in languages() {
        let errors = check(language.id, "( { ] fn def \"\n");
        assert_eq!(errors, vec![], "{}", language.id);
    }
}
