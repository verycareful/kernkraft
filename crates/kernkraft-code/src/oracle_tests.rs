// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The colours of a kept tree against tree-sitter-highlight, which reads the whole text for
//! every question: the same grammars and queries have to give the same colours.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

use crate::highlight::{push_piece, Class, Piece};
use crate::layers::TreeColours;
use crate::tree::{config, grammar, highlights_of, injected, CAPTURES};

fn oracle_config(id: &str) -> Option<&'static HighlightConfiguration> {
    static MADE: OnceLock<Mutex<HashMap<String, &'static HighlightConfiguration>>> =
        OnceLock::new();
    let mut made = MADE.get_or_init(Mutex::default).lock().unwrap();
    if let Some(known) = made.get(id) {
        return Some(known);
    }
    let g = grammar(id)?;
    let highlights = highlights_of(&g);
    let mut new =
        HighlightConfiguration::new(g.language, id, &highlights, g.injections, &g.locals).unwrap();
    let names: Vec<&str> = CAPTURES.iter().map(|(name, _)| *name).collect();
    new.configure(&names);
    let new: &'static HighlightConfiguration = Box::leak(Box::new(new));
    made.insert(id.to_owned(), new);
    Some(new)
}

/// The colours of the whole of `text` from tree-sitter-highlight.
fn oracle(id: &str, text: &str) -> Vec<Piece> {
    let mut highlighter = Highlighter::new();
    let events = highlighter
        .highlight(
            oracle_config(id).unwrap(),
            text.as_bytes(),
            None,
            None,
            |name| injected(name).and_then(oracle_config),
        )
        .unwrap();
    let mut out = Vec::new();
    let mut open: Vec<Class> = Vec::new();
    for event in events {
        match event.unwrap() {
            HighlightEvent::HighlightStart(h) => open.push(CAPTURES[h.0].1),
            HighlightEvent::HighlightEnd => {
                open.pop();
            }
            HighlightEvent::Source { start, end } => {
                if let Some(&class) = open.last() {
                    push_piece(&mut out, start, end, class);
                }
            }
        }
    }
    out
}

/// Where the two differ on `text`: the stretches, each with the class either gives it.
fn differences(id: &str, text: &str) -> Vec<(String, Option<Class>, Option<Class>)> {
    let paint = |pieces: Vec<Piece>| {
        let mut painted = vec![None; text.len()];
        for (start, end, class) in pieces {
            painted[start..end].fill(Some(class));
        }
        painted
    };
    let theirs = paint(oracle(id, text));
    let ours = paint(
        TreeColours::new(config(id).unwrap())
            .pieces(text, 0, text.len())
            .0,
    );
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let pair = (theirs[at], ours[at]);
        let start = at;
        while at < text.len() && (theirs[at], ours[at]) == pair {
            at += 1;
        }
        if pair.0 != pair.1 {
            let line = text[..start].matches('\n').count() + 1;
            let part = String::from_utf8_lossy(&text.as_bytes()[start..at]);
            out.push((format!("{line}: {part}"), pair.0, pair.1));
        }
    }
    out
}

/// Every file under the folders of `KERN_CODE_CORPUS` (separated by `:`) whose language
/// tree-sitter reads: `cargo test --release -p kernkraft-code --lib corpus -- --ignored
/// --nocapture`.
#[test]
#[ignore = "needs a folder of source files"]
fn corpus() {
    let folders = std::env::var("KERN_CODE_CORPUS").unwrap();
    let mut folders: Vec<std::path::PathBuf> = folders.split(':').map(Into::into).collect();
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    while let Some(folder) = folders.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().collect();
        entries.sort_by_key(|e| e.path());
        for entry in entries {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                folders.push(path);
                continue;
            }
            let Some(language) = crate::language_for(&path.to_string_lossy(), None) else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let count = counts.entry(language.id).or_default();
            if config(language.id).is_none() || text.len() > 200_000 || count.0 >= 150 {
                continue;
            }
            count.0 += 1;
            let found = differences(language.id, &text);
            if !found.is_empty() {
                count.1 += 1;
                if count.1 <= 3 {
                    println!("{}: {} differ", path.display(), found.len());
                    for (part, theirs, ours) in found.iter().take(4) {
                        let part: String = part.chars().take(70).collect();
                        println!("    {part:?} theirs {theirs:?} ours {ours:?}");
                    }
                }
            }
        }
    }
    println!("{counts:?}");
}

/// Text in other languages, and a macro body that is not Rust, where the body's own reading
/// takes the text between two strings for a string.
#[test]
fn texts_in_other_languages() {
    let body = "    \"break\"  pub struct Break\n    \"box\"  pub struct Box\n".repeat(12);
    for (id, text) in [
        (
            "rust",
            format!("keywords! {{\n{body}}}\nfn f() {{ vec![a(1), b!(c, \"d\")]; }}\n"),
        ),
        (
            "html",
            "<p class=\"a\">x</p>\n<style>a { color: red; }</style>\n<script>\nfunction f(a) \
             { const b = a; return `x${b}y`; }\n</script>\n"
                .to_owned(),
        ),
        (
            "javascript",
            "const x = css`a { color: ${y}; }`; f(x);\n".to_owned(),
        ),
        (
            "lua",
            "ffi.cdef[[ int printf(const char *fmt, ...); ]]\nlocal a = 1\nreturn a\n".to_owned(),
        ),
        (
            "php",
            "<?php $a = <<<HTML\n<p id=\"x\">$b</p>\nHTML;\necho $a;\n".to_owned(),
        ),
    ] {
        assert_eq!(differences(id, &text), vec![], "{id}");
    }
}

/// Local variables: a use takes its definition's colour, and a name that is a function
/// elsewhere is not one where it is a variable.
#[test]
fn local_variables() {
    for (id, text) in [
        ("javascript", "function f(require, B) { const C = B; require(C); { let D = C; g(D, B); } }\nrequire(C, D);\n"),
        ("typescript", "function f(a: T, b?: U) { return (x) => a(x, b, module); }\nmodule.a;\n"),
        ("ruby", "def a(b, *c)\n  d = b\n  [1].each { |e| puts e, d, z }\n  e d\nend\nb = 1\ndef f\n  b\nend\n"),
        ("lua", "local a = 1\nfunction F(b) for c = 1, b do G(c, a, b) end return F end\nprint(a, c)\n"),
        ("csharp", "class A { void F(int b) { var c = b; G(c, b, D); foreach (var e in c) { e.H(); } } }\n"),
    ] {
        assert_eq!(differences(id, text), vec![], "{id}");
    }
}
