// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Markdown states no direction, so each list, quote and alert gets a `dir`
//! from the first letter under it (text and code spans), which puts its
//! indent and bar on the right side. The cases are Kern Android's
//! `MarkdownDirectionTest`; a letter's direction is its Unicode bidi class
//! (UAX #9: L is left to right, R and AL right to left).

mod common;

use common::{attr, body, opening_tags};

/// The `dir` of each opening `tag` in the body of `source`, in order.
fn dirs(source: &str, tag: &str) -> Vec<Option<String>> {
    let html = body(source);
    opening_tags(&html, tag)
        .iter()
        .map(|t| attr(t, "dir").map(str::to_owned))
        .collect()
}

fn some(dir: &str) -> Option<String> {
    Some(dir.to_owned())
}

#[test]
fn list_direction() {
    assert_eq!(
        dirs("- 1 \u{05E9}\u{05DC}\u{05D5}\u{05DD}\n- hello\n", "ul"),
        [some("rtl")]
    );
    assert_eq!(
        dirs("1. hello\n2. \u{05E9}\u{05DC}\u{05D5}\u{05DD}\n", "ol"),
        [some("ltr")]
    );
    assert_eq!(
        dirs("- **\u{05E9}\u{05DC}\u{05D5}\u{05DD}**\n  - hello\n", "ul"),
        [some("rtl"), some("ltr")]
    );
}

#[test]
fn quote_and_alert_direction() {
    assert_eq!(
        dirs("> \u{0645}\u{0631}\u{062D}\u{0628}\u{0627}\n", "blockquote"),
        [some("rtl")]
    );
    assert_eq!(dirs("> hello\n", "blockquote"), [some("ltr")]);
    let alert = body("> [!NOTE]\n> \u{0645}\u{0631}\u{062D}\u{0628}\u{0627}\n");
    let divs = opening_tags(&alert, "div");
    assert_eq!(divs.len(), 1, "{alert}");
    assert_eq!(attr(divs[0], "dir"), Some("rtl"), "{alert}");
    assert_eq!(
        attr(divs[0], "class"),
        Some("markdown-alert markdown-alert-note")
    );
}

#[test]
fn no_letters_no_direction() {
    assert_eq!(dirs("- 1\n- 2\n", "ul"), [None]);
}

/// A code span's letters count; a code block's do not, since code goes line
/// by line on its own.
#[test]
fn code_spans_count_code_blocks_do_not() {
    assert_eq!(dirs("- `\u{05D0}` then b\n", "ul"), [some("rtl")]);
    assert_eq!(
        dirs("> ```\n> \u{05D0}\n> ```\n>\n> b\n", "blockquote"),
        [some("ltr")]
    );
}

/// The attribute is added to the rest of the tag: the source lines, a
/// list's start number and a task list's markup stay.
#[test]
fn direction_keeps_the_rest_of_the_tag() {
    let html = body("3. \u{05D0}\n4. b\n");
    let ol = opening_tags(&html, "ol");
    assert_eq!(attr(ol[0], "dir"), Some("rtl"), "{html}");
    assert_eq!(attr(ol[0], "start"), Some("3"), "{html}");
    assert_eq!(attr(ol[0], "data-sourcepos"), Some("1:1-2:4"), "{html}");

    let html = body("- [ ] a\n- [x] b\n");
    let ul = opening_tags(&html, "ul");
    assert_eq!(attr(ul[0], "dir"), Some("ltr"), "{html}");
    assert_eq!(opening_tags(&html, "input").len(), 2, "{html}");
    assert!(html.contains("</ul>"), "{html}");
}
