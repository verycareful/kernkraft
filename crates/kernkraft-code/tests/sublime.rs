// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours from bat's syntax set for the languages tree-sitter does not cover: samples per
//! language, long lines left plain, the range asked for, and which table languages have
//! no colours at all.

use kernkraft_code::{
    highlight, language_by_id, languages, Class, LEGACY_LANGUAGES, SUBLIME_LANGUAGES,
    TREE_SITTER_LANGUAGES,
};

fn classes(language: &str, source: &str) -> Vec<(String, Class)> {
    let units: Vec<u16> = source.encode_utf16().collect();
    highlight(language, source, 0, units.len())
        .into_iter()
        .map(|s| (String::from_utf16_lossy(&units[s.start..s.end]), s.class))
        .collect()
}

/// Whether some span of `class` covers `text` (spans of one class next to each other join).
fn has(found: &[(String, Class)], text: &str, class: Class) -> bool {
    found.iter().any(|(t, c)| *c == class && t.contains(text))
}

#[test]
fn each_language_colours_its_sample() {
    let samples: &[(&str, &str, &str, Class)] = &[
        (
            "haskell",
            "-- note\nmain = putStrLn \"hi\"\n",
            "-- note",
            Class::Comment,
        ),
        (
            "haskell",
            "-- note\nmain = putStrLn \"hi\"\n",
            "\"hi\"",
            Class::String,
        ),
        ("perl", "# note\nmy $s = 'hi';\n", "# note", Class::Comment),
        ("perl", "# note\nmy $s = 'hi';\n", "my", Class::Keyword),
        ("yaml", "# note\nname: 'hi'\n", "# note", Class::Comment),
        ("yaml", "# note\nname: 'hi'\n", "'hi'", Class::String),
        ("json", "{\"a\": 12}\n", "12", Class::Number),
        ("toml", "# note\nx = \"hi\"\n", "\"hi\"", Class::String),
        (
            "markdown",
            "# Title\n\nsome *text*\n",
            "Title",
            Class::Heading,
        ),
        ("dockerfile", "FROM alpine\n", "FROM", Class::Keyword),
        (
            "scala",
            "// note\nval s = \"hi\"\n",
            "// note",
            Class::Comment,
        ),
        ("dart", "// note\nvar s = 'hi';\n", "'hi'", Class::String),
        (
            "makefile",
            "# note\nall:\n\techo hi\n",
            "# note",
            Class::Comment,
        ),
        ("xml", "<a href=\"x\">t</a>\n", "a", Class::Tag),
        (
            "fsharp",
            "// note\nlet s = \"hi\"\n",
            "\"hi\"",
            Class::String,
        ),
        ("octave", "% note\nx = 'hi';\n", "% note", Class::Comment),
    ];
    for &(lang, source, text, class) in samples {
        let found = classes(lang, source);
        assert!(
            has(&found, text, class),
            "{lang}: {text} as {class:?} in {found:?}"
        );
    }
}

#[test]
fn punctuation_of_a_string_takes_the_string_colour() {
    let found = classes("perl", "my $s = 'hi';\n");
    assert!(has(&found, "'hi'", Class::String), "{found:?}");
}

#[test]
fn a_long_line_is_plain_and_the_next_still_coloured() {
    let source = format!("x: \"{}\"\n# note\n", "a".repeat(20_000));
    let found = classes("yaml", &source);
    assert!(
        found.iter().all(|(t, _)| t.len() < 10_000),
        "long line coloured"
    );
    assert!(has(&found, "# note", Class::Comment), "{found:?}");
}

#[test]
fn spans_stay_inside_the_range_asked_for() {
    let source = "# one\n# two\n# three\n";
    let spans = highlight("yaml", source, 6, 11);
    assert!(!spans.is_empty());
    assert!(
        spans.iter().all(|s| s.start >= 6 && s.end <= 11),
        "{spans:?}"
    );
}

#[test]
fn table_ids_exist_and_do_not_overlap_tree_sitter() {
    for (id, _) in SUBLIME_LANGUAGES {
        assert!(language_by_id(id).is_some(), "{id} is not in the table");
        assert!(
            !TREE_SITTER_LANGUAGES.contains(id),
            "{id} is coloured twice"
        );
    }
}

/// The table's languages that no engine colours yet. Kept here so a change shows up; the
/// maintainer ruled (2026-12-21) that the rest get ports of their CodeMirror modes.
const UNCOVERED: &[&str] = &[
    "angular-template",
    "apl",
    "asn-1",
    "asterisk",
    "closure-stylesheets-gss",
    "cql",
    "cypher",
    "dtd",
    "dylan",
    "ebnf",
    "ecl",
    "eiffel",
    "esper",
    "factor",
    "fcl",
    "forth",
    "gas",
    "gherkin",
    "haxe",
    "hxml",
    "idl",
    "liquid",
    "mathematica",
    "mirc",
    "modelica",
    "mscgen",
    "msgenny",
    "mumps",
    "ntriples",
    "oz",
    "pig",
    "powershell",
    "pug",
    "q",
    "sas",
    "sieve",
    "smalltalk",
    "sparql",
    "squirrel",
    "tiddlywiki",
    "tiki-wiki",
    "ttcn",
    "ttcn-cfg",
    "turtle",
    "vb-net",
    "vbscript",
    "velocity",
    "web-idl",
    "webassembly",
    "xquery",
    "xu",
    "yacas",
];

#[test]
fn every_other_language_has_an_engine() {
    let mut missing: Vec<&str> = languages()
        .iter()
        .map(|l| l.id)
        .filter(|id| {
            !TREE_SITTER_LANGUAGES.contains(id)
                && !SUBLIME_LANGUAGES.iter().any(|(s, _)| s == id)
                && !LEGACY_LANGUAGES.contains(id)
        })
        .collect();
    missing.sort_unstable();
    assert_eq!(missing, UNCOVERED);
}
