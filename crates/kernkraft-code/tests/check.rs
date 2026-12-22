// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Syntax errors from tree-sitter: missing and unexpected symbols per language, valid code
//! clean, UTF-16 positions, the cap, and bad input safe.

use kernkraft_code::{check, ErrorKind, MAX_ERRORS};

#[test]
fn valid_code_has_no_errors() {
    let samples = [
        ("rust", "fn main() { let x = 1; }\n"),
        ("python", "def f(x):\n    return x\n"),
        ("javascript", "function f(a) { return a + 1; }\n"),
        ("typescript", "let x: number = 1;\n"),
        ("c", "int main(void) { return 0; }\n"),
        ("java", "class A { void f() { int x = 1; } }\n"),
        ("go", "package main\nfunc main() {}\n"),
        ("html", "<p>hi</p>\n"),
        ("css", "a { color: red; }\n"),
        ("sql", "SELECT a FROM b;\n"),
        ("lua", "local x = 1\n"),
    ];
    for (lang, src) in samples {
        assert!(
            check(lang, src).is_empty(),
            "{lang}: {:?}",
            check(lang, src)
        );
    }
}

#[test]
fn missing_symbols_are_found() {
    let cases = [
        ("c", "int main(void) { return 0 }\n", ";"),
        ("java", "class A { void f() { int x = 1 } }\n", ";"),
        ("rust", "fn main() { let x = (1 + 2; }\n", ")"),
    ];
    for (lang, src, symbol) in cases {
        let errors = check(lang, src);
        assert!(
            errors
                .iter()
                .any(|e| e.kind == ErrorKind::Missing && e.symbol == symbol && e.from == e.to),
            "{lang}: {errors:?}"
        );
    }
}

#[test]
fn unexpected_text_is_found() {
    let cases = [
        ("python", "def f(x)\n    return x\n"),
        ("javascript", "let x = ) 1;\n"),
        ("css", "a { color: red; } }\n"),
        ("go", "package main\nfunc main() { ] }\n"),
    ];
    for (lang, src) in cases {
        let errors = check(lang, src);
        assert!(!errors.is_empty(), "{lang}: no errors");
    }
    let errors = check("javascript", "let x = ) 1;\n");
    assert!(
        errors
            .iter()
            .any(|e| e.kind == ErrorKind::Unexpected && e.symbol == ")"),
        "{errors:?}"
    );
}

#[test]
fn positions_are_utf16() {
    let src = "// é😀\nint main(void) { return 0 }\n";
    let errors = check("c", src);
    let Some(missing) = errors.iter().find(|e| e.kind == ErrorKind::Missing) else {
        panic!("no missing symbol in {errors:?}");
    };
    let units: Vec<u16> = src.encode_utf16().collect();
    let before = String::from_utf16_lossy(&units[..missing.from]);
    assert!(before.ends_with("return 0"), "{before:?}");
}

#[test]
fn other_languages_are_not_checked() {
    assert!(check("haskell", "main = (").is_empty());
    assert!(check("no-such-language", "(").is_empty());
}

#[test]
fn errors_stop_at_the_cap_and_bad_input_is_safe() {
    let many = "int f() { return 0 }\n".repeat(300);
    assert!(check("c", &many).len() <= MAX_ERRORS);
    let deep = "(".repeat(20_000);
    let _ = check("javascript", &deep);
    let _ = check("python", "\u{feff}\0\0é😀 def ( : \"\n\t[");
}

#[test]
fn a_parse_that_runs_too_long_stops() {
    let text = "<div>".repeat(200_000);
    let started = std::time::Instant::now();
    let _ = kernkraft_code::check("html", &text);
    assert!(started.elapsed().as_secs() < 15, "{:?}", started.elapsed());
}

#[test]
fn languages_on_a_borrowed_grammar_are_not_checked() {
    for (language, text) in [
        (
            "plsql",
            "DECLARE v NUMBER := 1; BEGIN IF v > 0 THEN NULL; END IF; END;",
        ),
        (
            "ms-sql",
            "DECLARE @v INT = 1; SELECT TOP 10 [name] FROM [dbo].[t]; GO",
        ),
        (
            "cql",
            "CREATE KEYSPACE k WITH replication = {'class': 'SimpleStrategy'};",
        ),
        ("closure-stylesheets-gss", "@def BG_COLOR #fff;"),
        (
            "c-header",
            "namespace kern { class Foo { public: virtual ~Foo(); }; }",
        ),
        ("zsh", "arr=(${(s:,:)str})"),
    ] {
        assert_eq!(kernkraft_code::check(language, text), vec![], "{language}");
    }
}

#[test]
fn css_range_conditions_are_not_marked() {
    let text = "@media (width >= 600px) { a { color: red; } }\n@container (width > 400px) { b { color: blue; } }\n";
    assert_eq!(kernkraft_code::check("css", text), vec![]);
    // A real error elsewhere is still found.
    assert!(!kernkraft_code::check("css", "a { color: red; \n").is_empty());
}
