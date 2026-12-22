// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! An open document: after any change it answers as one opened with the changed text does, for
//! any range, in every language; a call for another revision or a change that does not fit is
//! refused and changes nothing.

#![allow(clippy::unwrap_used)]

mod common;

use common::{check, highlight, open};
use kernkraft_code::{
    languages, Change, Class, CodeDocument, CodeDocuments, DocumentError, Span, MAX_CODE_UNITS,
};

fn change(from: usize, to: usize, text: &str) -> Change {
    Change {
        from,
        to,
        text: text.to_owned(),
    }
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Numbers that look random and are the same in every run (an LCG, Knuth's MMIX constants).
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % n.max(1)
    }
}

/// `full` cut to `from..to`.
fn cut(full: &[Span], from: usize, to: usize) -> Vec<Span> {
    full.iter()
        .map(|s| Span {
            start: s.start.max(from),
            end: s.end.min(to),
            class: s.class,
        })
        .filter(|s| s.start < s.end)
        .collect()
}

/// Text with a bit of the syntax of many languages, comments and strings over lines included.
const SAMPLE: &str = "// note é\n/* a\n b */\nfn main() { let s = \"hi😀\"; f(s, 1.5); }\n\
    <p class=\"a\">x</p>\n<script>const x = `a ${s} b`; /* c */</script>\n\
    # head\ndef f(x):\n    '''doc\n    more'''\n    return x + 1\n\
    vec![a, \"b\", 3];\n--[[ long\n ]]\nlocal y = { 'k', [2] = x }\n{\"j\": [true, null]}\n";

#[test]
fn an_edited_document_answers_as_a_new_one_in_every_language() {
    let pieces = [
        "\"", "'", "/*", "*/", "\n", "{", "}", "(", " = 1", "é😀", "<", "`", "x", "#", "//", "",
    ];
    let mut numbers = Numbers(7);
    for language in languages() {
        let mut document = open(language.id, &SAMPLE.repeat(2));
        for step in 0..12 {
            let text = document.text().to_owned();
            // Some questions between the changes, so that there is something kept.
            if step % 3 != 1 {
                let from = numbers.below(units(&text));
                document.highlight(step, from, from + 200).unwrap();
            }
            let bounds: Vec<usize> = text
                .chars()
                .scan(0, |at, c| {
                    let here = *at;
                    *at += c.len_utf16();
                    Some(here)
                })
                .collect();
            let mut places: Vec<usize> = (0..4)
                .map(|_| bounds[numbers.below(bounds.len())])
                .collect();
            places.sort_unstable();
            let near = places[1].min(places[0] + 8);
            let near = *bounds.iter().rfind(|&&b| b <= near).unwrap();
            let changes = [
                change(places[0], near, pieces[numbers.below(pieces.len())]),
                change(places[2], places[2], pieces[numbers.below(pieces.len())]),
            ];
            document.edit(step, &changes).unwrap();
        }
        let text = document.text().to_owned();
        let all = units(&text);
        let fresh = highlight(language.id, &text, 0, all);
        for _ in 0..3 {
            let from = numbers.below(all);
            let to = (from + 1 + numbers.below(300)).min(all);
            let asked = document.highlight(12, from, to).unwrap().spans;
            assert_eq!(asked, cut(&fresh, from, to), "{} {from}..{to}", language.id);
        }
        assert_eq!(
            document.highlight(12, 0, all).unwrap().spans,
            fresh,
            "{}",
            language.id
        );
        assert_eq!(
            document.check(12).unwrap().errors,
            check(language.id, &text),
            "{}",
            language.id
        );
    }
}

#[test]
fn a_change_far_above_recolours_what_is_below() {
    // Rust through tree-sitter, Haskell and Scala line by line: a comment opened at the top
    // reaches the end of the text.
    for (language, line, open_comment) in [
        ("rust", "let x = 1;\n", "/*"),
        ("haskell", "x = 1\n", "{-"),
        ("scala", "val x = 1\n", "/*"),
    ] {
        if language == "rust" && cfg!(not(feature = "grammars")) {
            continue;
        }
        let mut document = open(language, &line.repeat(4_000));
        let all = units(document.text());
        let is_comment = |spans: Vec<Span>| spans.iter().all(|s| s.class == Class::Comment);
        assert!(!is_comment(
            document.highlight(0, all - 40, all).unwrap().spans
        ));
        assert_eq!(document.edit(0, &[change(0, 0, open_comment)]), Ok(1));
        let spans = document.highlight(1, all - 40, all).unwrap().spans;
        assert!(
            !spans.is_empty() && is_comment(spans.clone()),
            "{language}: {spans:?}"
        );
        assert_eq!(document.edit(1, &[change(0, 2, "")]), Ok(2));
        assert!(!is_comment(
            document.highlight(2, all - 40, all).unwrap().spans
        ));
    }
}

#[test]
fn changes_count_in_the_text_before_any_of_them() {
    let mut document = open("rust", "a é😀 b\n");
    let changes = [
        change(0, 1, "let"),
        change(2, 5, "x"),
        change(6, 6, "= "),
        change(7, 7, ";"),
    ];
    assert_eq!(document.edit(0, &changes), Ok(1));
    assert_eq!(document.text(), "let x = b;\n");
    assert_eq!(document.revision(), 1);
}

#[test]
fn a_call_for_another_revision_is_refused() {
    let mut document = open("rust", "fn a() {}\n");
    document.edit(0, &[change(0, 0, "x")]).unwrap();
    let wrong = DocumentError::WrongRevision {
        current: 1,
        asked: 0,
    };
    assert_eq!(document.edit(0, &[change(0, 0, "y")]), Err(wrong.clone()));
    assert_eq!(document.highlight(0, 0, 5), Err(wrong.clone()));
    assert_eq!(document.check(0), Err(wrong));
    assert_eq!(document.text(), "xfn a() {}\n");
}

#[test]
fn a_change_that_does_not_fit_changes_nothing() {
    let text = "é😀 = 1\n";
    let mut document = open("python", text);
    let fits = change(0, 1, "x");
    for bad in [
        change(3, 100, ""),
        change(2, 3, ""),
        change(4, 3, ""),
        change(0, 0, "over the one before"),
    ] {
        assert_eq!(
            document.edit(0, &[fits.clone(), bad.clone()]),
            Err(DocumentError::BadChange { index: 1 }),
            "{bad:?}"
        );
    }
    assert_eq!((document.text(), document.revision()), (text, 0));
}

#[test]
fn a_text_over_the_limit_is_plain_until_it_shrinks() {
    let text = "{\"a\": 100}\n".repeat(MAX_CODE_UNITS / 11 + 1);
    let mut document = open("json", &text);
    let colours = document.highlight(0, 0, 100).unwrap();
    assert!(colours.spans.is_empty() && !colours.complete);
    document.edit(0, &[change(11, units(&text), "")]).unwrap();
    assert!(!document.highlight(1, 0, 11).unwrap().spans.is_empty());
}

#[test]
fn thousands_of_changes_at_once_are_one_pass() {
    let line = "let name = 1; // é\n";
    let mut document = open("rust", &line.repeat(20_000));
    document.highlight(0, 0, 100).unwrap();
    let changes: Vec<Change> = (0..20_000)
        .map(|i| change(i * units(line) + 4, i * units(line) + 8, "other"))
        .collect();
    let started = std::time::Instant::now();
    document.edit(0, &changes).unwrap();
    // Reading the text once for each change would take minutes.
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    assert_eq!(
        document.text(),
        line.replace("name", "other").repeat(20_000)
    );
}

#[test]
fn handles_name_open_documents() {
    let documents = CodeDocuments::default();
    let a = documents.open("rust", "fn a() {}\n".to_owned()).unwrap();
    let b = documents.open("json", "{}\n".to_owned()).unwrap();
    assert_ne!(a, b);
    assert_eq!(documents.edit(a, 0, &[change(3, 4, "b")]), Ok(1));
    assert!(documents.check(b, 0).unwrap().complete);
    documents.close(a).unwrap();
    let gone = DocumentError::UnknownHandle(a);
    assert_eq!(documents.highlight(a, 1, 0, 5), Err(gone.clone()));
    assert_eq!(documents.close(a), Err(gone));
    assert!(documents.open("rust", String::new()).unwrap() > b);
    assert_eq!(
        documents.open("no-such-language", String::new()),
        Err(DocumentError::UnknownLanguage(
            "no-such-language".to_owned()
        ))
    );
    assert!(CodeDocument::open("rust", String::new()).is_ok());
}

/// How long a question may take here: its budget is 1.5 seconds, and the rest is for a debug
/// build on a busy machine.
#[cfg(feature = "grammars")]
const LONGEST_ANSWER: std::time::Duration = std::time::Duration::from_secs(10);

/// Finding the colour of each definition walks down to it, so thousands of definitions inside
/// each other would take minutes.
#[cfg(feature = "grammars")]
#[test]
fn definitions_deep_in_each_other_keep_to_the_budget() {
    let depth = 4_000;
    let text = format!(
        "{}{}",
        "function f(a){ a; ".repeat(depth),
        "}".repeat(depth)
    );
    let mut document = open("javascript", &text);
    let started = std::time::Instant::now();
    let colours = document.highlight(0, 0, units(&text)).unwrap();
    assert!(
        started.elapsed() < LONGEST_ANSWER,
        "{:?}",
        started.elapsed()
    );
    assert!(!colours.complete);
}

/// Asks about `from..to` of `text` until the answer is complete.
fn asked_to_the_end(language: &str, text: &str, from: usize, to: usize) {
    /// Each question works for 1.5 seconds, so this many would be 45.
    const QUESTIONS: usize = 30;
    let mut document = open(language, text);
    let found = (0..QUESTIONS)
        .map(|_| document.highlight(0, from, to).unwrap())
        .find(|found| found.complete);
    assert!(found.is_some_and(|f| !f.spans.is_empty()), "{language}");
}

/// The definitions looked up are kept from one question to the next.
#[cfg(feature = "grammars")]
#[test]
fn asking_again_looks_up_the_rest_of_the_definitions() {
    let depth = 800;
    let text = format!(
        "{}{}",
        "function f(a){ a; ".repeat(depth),
        "}".repeat(depth)
    );
    asked_to_the_end("javascript", &text, 0, units(&text));
}

/// The lines read are kept from one question to the next.
#[test]
fn asking_again_reads_the_rest_of_the_lines() {
    let text = "x = f 1 -- note\n".repeat(20_000);
    let all = units(&text);
    asked_to_the_end("haskell", &text, all - 100, all);
}

/// A range too full for one question gets there in shorter ones.
#[cfg(feature = "grammars")]
#[test]
fn a_shorter_range_is_answered_whole() {
    let text = format!("fn f() {{\n{}}}\n", "    a!(x);\n".repeat(40_000));
    let all = units(&text);
    asked_to_the_end("rust", &text, all - 4_000, all);
}

/// Unclosed tags take the parser longer than a check may: no errors, and not a clean text.
#[cfg(feature = "grammars")]
#[test]
fn a_check_out_of_time_is_not_complete() {
    let checked = open("html", &"<div>".repeat(190_000)).check(0).unwrap();
    assert!(!checked.complete, "{} errors", checked.errors.len());
    let over = "x = 1\n".repeat(MAX_CODE_UNITS / 6 + 1);
    assert!(!open("python", &over).check(0).unwrap().complete);
    assert!(open("python", "x = (\n").check(0).unwrap().complete);
}
