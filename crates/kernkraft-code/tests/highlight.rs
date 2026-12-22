// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours from tree-sitter: each language colours its keywords, strings and
//! comments; spans are UTF-16, cut to the range asked for; bad input is safe.

use kernkraft_code::{highlight, language_by_id, Class, Span, TREE_SITTER_LANGUAGES};

/// The text of each span of `source` with its class.
fn classes(language: &str, source: &str) -> Vec<(String, Class)> {
    let units: Vec<u16> = source.encode_utf16().collect();
    highlight(language, source, 0, units.len())
        .into_iter()
        .map(|s| (String::from_utf16_lossy(&units[s.start..s.end]), s.class))
        .collect()
}

fn has(found: &[(String, Class)], text: &str, class: Class) -> bool {
    found.iter().any(|(t, c)| t == text && *c == class)
}

#[test]
fn each_language_colours_a_keyword_a_string_and_a_comment() {
    let samples: &[(&str, &str, &str, &str, &str)] = &[
        (
            "rust",
            "// note\nfn main() { let s = \"hi\"; }\n",
            "fn",
            "\"hi\"",
            "// note",
        ),
        (
            "python",
            "# note\ndef f():\n    return 'hi'\n",
            "def",
            "'hi'",
            "# note",
        ),
        (
            "javascript",
            "// note\nconst s = 'hi';\n",
            "const",
            "'hi'",
            "// note",
        ),
        (
            "jsx",
            "// note\nconst e = <div>{'hi'}</div>;\n",
            "const",
            "'hi'",
            "// note",
        ),
        (
            "typescript",
            "// note\nlet s: string = 'hi';\n",
            "let",
            "'hi'",
            "// note",
        ),
        (
            "tsx",
            "// note\nconst s: string = 'hi';\n",
            "const",
            "'hi'",
            "// note",
        ),
        (
            "c",
            "/* note */\nint main(void) { return 0; }\nconst char *s = \"hi\";\n",
            "return",
            "\"hi\"",
            "/* note */",
        ),
        (
            "cpp",
            "// note\nclass A {};\nconst char *s = \"hi\";\n",
            "class",
            "\"hi\"",
            "// note",
        ),
        (
            "csharp",
            "// note\nclass A { string s = \"hi\"; }\n",
            "class",
            "\"hi\"",
            "// note",
        ),
        (
            "go",
            "// note\npackage main\nvar s = \"hi\"\n",
            "package",
            "\"hi\"",
            "// note",
        ),
        (
            "java",
            "// note\nclass A { String s = \"hi\"; }\n",
            "class",
            "\"hi\"",
            "// note",
        ),
        (
            "kotlin",
            "// note\nfun main() { val s = \"hi\" }\n",
            "fun",
            "\"hi\"",
            "// note",
        ),
        (
            "swift",
            "// note\nlet s = \"hi\"\n",
            "let",
            "\"hi\"",
            "// note",
        ),
        (
            "ruby",
            "# note\ndef f\n  'hi'\nend\n",
            "def",
            "'hi'",
            "# note",
        ),
        (
            "php",
            "<?php\n// note\n$s = 'hi';\nreturn $s;\n",
            "return",
            "'hi'",
            "// note",
        ),
        (
            "shell",
            "# note\nif true; then echo \"hi\"; fi\n",
            "if",
            "\"hi\"",
            "# note",
        ),
        (
            "lua",
            "-- note\nlocal s = 'hi'\n",
            "local",
            "'hi'",
            "-- note",
        ),
        (
            "sql",
            "-- note\nSELECT 'hi' FROM t;\n",
            "SELECT",
            "'hi'",
            "-- note",
        ),
    ];
    for &(language, source, keyword, string, comment) in samples {
        let found = classes(language, source);
        assert!(
            has(&found, keyword, Class::Keyword),
            "{language} keyword in {found:?}"
        );
        assert!(
            found
                .iter()
                .any(|(t, c)| t.contains(string) && *c == Class::String),
            "{language} string in {found:?}"
        );
        assert!(
            has(&found, comment, Class::Comment),
            "{language} comment in {found:?}"
        );
    }
}

#[test]
fn html_colours_its_tags_and_the_script_and_style_inside() {
    let found = classes(
        "html",
        "<p class=\"a\">x</p><script>let n = 1;</script><style>a { color: red; }</style>",
    );
    assert!(has(&found, "p", Class::Tag), "{found:?}");
    assert!(has(&found, "let", Class::Keyword), "{found:?}");
    assert!(
        found
            .iter()
            .any(|(t, c)| t == "color" && *c == Class::Property),
        "{found:?}"
    );
    let css = classes("css", "a { color: red; } /* c */");
    assert!(has(&css, "/* c */", Class::Comment), "{css:?}");
}

#[test]
fn spans_are_utf16_and_cut_to_the_range() {
    // The emoji is two UTF-16 units, so the string after it starts at unit 13.
    let source = "// 😀 x\nlet s = \"é\";";
    let all = highlight("rust", source, 0, 100);
    assert_eq!(
        all.first(),
        Some(&Span {
            start: 0,
            end: 7,
            class: Class::Comment
        })
    );
    let string = all.iter().find(|s| s.class == Class::String).copied();
    assert_eq!(string.map(|s| (s.start, s.end)), Some((16, 19)));
    // Asking for units 3..17: the comment and the string are cut to it.
    let part = highlight("rust", source, 3, 17);
    assert_eq!(
        part.first().map(|s| (s.start, s.class)),
        Some((3, Class::Comment))
    );
    assert!(part.iter().all(|s| s.start >= 3 && s.end <= 17), "{part:?}");
    assert!(highlight("rust", source, 5, 5).is_empty());
}

#[test]
fn cql_and_angular_templates_borrow_sql_and_html() {
    let found = classes("cql", "SELECT name FROM users; -- note\n");
    assert!(has(&found, "SELECT", Class::Keyword), "{found:?}");
    let found = classes("angular-template", "<div *ngIf=\"ok\">{{ x }}</div>\n");
    assert!(has(&found, "div", Class::Tag), "{found:?}");
    let found = classes("closure-stylesheets-gss", "a { color: red; }\n");
    assert!(has(&found, "color", Class::Property), "{found:?}");
}

#[test]
fn an_unknown_language_gives_nothing() {
    assert!(highlight("no-such-language", "x", 0, 1).is_empty());
}

#[test]
fn every_tree_sitter_language_is_in_the_table() {
    for id in TREE_SITTER_LANGUAGES {
        assert!(language_by_id(id).is_some(), "{id}");
    }
}

#[test]
fn malformed_and_deep_input_never_panics() {
    let deep = "(".repeat(20_000);
    let braces = "{[".repeat(10_000);
    for id in TREE_SITTER_LANGUAGES {
        for source in [
            "",
            "\"",
            "/*",
            "<",
            "fn (",
            "\u{0}\u{FFFD}\r",
            deep.as_str(),
            braces.as_str(),
        ] {
            let _ = highlight(id, source, 0, source.len() * 2);
        }
    }
}

#[test]
fn a_span_keeps_to_the_range_when_it_starts_inside_a_surrogate_pair() {
    // `from` 4 falls between the two halves of the emoji (units 3 and 4).
    let text = "// \u{1F600} x\nfn a() {}\n";
    for span in highlight("rust", text, 4, 6) {
        assert!(span.start >= 4 && span.end <= 6, "{span:?}");
    }
    for span in highlight("json", "\"\u{1F600}\"", 2, 4) {
        assert!(span.start >= 2 && span.end <= 4, "{span:?}");
    }
}

#[test]
fn a_file_with_only_carriage_returns_is_coloured_line_by_line() {
    let text = "# Title\r\rsome *text*\r";
    let spans = highlight("markdown", text, 0, text.len());
    assert!(spans.iter().any(|s| s.class == Class::Heading), "{spans:?}");
    assert!(
        spans.iter().any(|s| s.class == Class::Emphasis),
        "{spans:?}"
    );
}

#[test]
fn bat_spans_stop_before_the_line_ending() {
    let text = "# Title\n\nbody\n";
    for span in highlight("markdown", text, 0, text.len()) {
        let covered: String = text.encode_utf16().collect::<Vec<_>>()[span.start..span.end]
            .iter()
            .map(|&u| char::from(u as u8))
            .collect();
        assert!(!covered.ends_with('\n'), "{span:?} {covered:?}");
    }
}

#[test]
fn a_very_long_line_is_left_plain_for_bat_syntaxes() {
    let line = "a:".repeat(5_000);
    let started = std::time::Instant::now();
    let spans = highlight("less", &line, 0, line.len());
    assert!(spans.is_empty(), "{}", spans.len());
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn deep_unbalanced_nesting_stops_at_the_time_limit() {
    let text = "(".repeat(200_000);
    let started = std::time::Instant::now();
    let _ = highlight("rust", &text, 0, 100);
    assert!(started.elapsed().as_secs() < 15, "{:?}", started.elapsed());
}

#[test]
fn a_text_past_the_limit_is_left_plain_and_unchecked() {
    let text = "fn a() {}\n".repeat(kernkraft_code::MAX_CODE_UNITS / 10 + 1);
    assert!(highlight("rust", &text, 0, 20).is_empty());
    assert!(kernkraft_code::check("rust", &format!("{text}fn (")).is_empty());
}

#[test]
fn a_markdown_paragraph_longer_than_a_code_line_is_still_read() {
    // A comment opened on one long line of prose, as an unwrapped manuscript has.
    let text = format!("<!-- {} -->\n\nNext.\n", "word ".repeat(1_000));
    let n = text.encode_utf16().count();
    let spans = highlight("markdown", &text, 0, n);
    assert!(matches!(
        spans.first(),
        Some(Span { start: 0, end, class: Class::Comment }) if *end >= 5_000
    ));
}
