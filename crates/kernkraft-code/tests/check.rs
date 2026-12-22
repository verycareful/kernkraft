// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Syntax errors from tree-sitter: missing and unexpected symbols per language, valid code
//! clean, UTF-16 positions, the cap, and bad input safe.

#![cfg(feature = "grammars")]

mod common;

use common::check;
use kernkraft_code::{ErrorKind, MAX_ERRORS};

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
    let _ = check("html", &text);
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
        assert_eq!(check(language, text), vec![], "{language}");
    }
}

#[test]
fn css_range_conditions_are_not_marked() {
    let text = "@media (width >= 600px) { a { color: red; } }\n@container (width > 400px) { b { color: blue; } }\n";
    assert_eq!(check("css", text), vec![]);
    // A real error elsewhere is still found.
    assert!(!check("css", "a { color: red; \n").is_empty());
}

/// Each comparison in the condition is an error of its own to the grammar. Reading the text above
/// it again for each would take minutes.
#[test]
fn a_long_css_condition_is_read_once() {
    let text = format!(
        "@media {}(a) {{ b {{ c: d }} }}",
        "(a > 1) and ".repeat(40_000)
    );
    let started = std::time::Instant::now();
    assert_eq!(check("css", &text), vec![]);
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
}

#[test]
fn a_css_error_after_a_condition_is_found() {
    let text = "@media (width >= 600px) { a { color: red; } } }\n";
    let errors = check("css", text);
    assert!(!errors.is_empty());
    let end = text.rfind('}').unwrap_or_default();
    assert!(errors.iter().all(|e| e.from >= end), "{errors:?}");
}

#[test]
fn ruby_one_line_methods_are_not_marked() {
    for line in [
        "def a = puts \"hi\"",
        "def a() = puts \"hi\"",
        "def a(x, y = (1)) = puts x, y",
        "def a?(x)= puts x",
        "def self.a = puts \"hi\"",
        "def ==(other) = puts other",
        "private def a = puts \"hi\"",
        "def a = raise ArgumentError, \"no\"",
        "def a = render json: x, status: 1",
        "def a = é.fetch :b, 1",
    ] {
        let text = format!("class C\n  {line}\n  def b\n    1\n  end\nend\n");
        assert_eq!(check("ruby", &text), vec![], "{line}");
    }
}

#[test]
fn ruby_is_still_checked_around_a_one_line_method() {
    // The error is on the last line, not the method's.
    let text = "def a = puts \"hi\"\nx = ) 1\n";
    let errors = check("ruby", text);
    let line = text.find("x =").unwrap_or_default();
    assert!(!errors.is_empty());
    assert!(errors.iter().all(|e| e.from >= line), "{errors:?}");
    // None of these is a one-line method.
    for text in [
        "def a(x = ) 1)\nend\n",
        "def a=(v) ) 1\nend\n",
        "undef a = ) 1\n",
        "x = ) 1\n",
        "def a == ) 1\nend\n",
    ] {
        assert!(!check("ruby", text).is_empty(), "{text}");
    }
}

#[test]
fn a_one_line_method_hides_no_error_elsewhere_in_its_class() {
    let text = "class C\n  def a = raise Foo, \"é\"\n  def b\n    x = ) 1\n  end\nend\n";
    let errors = check("ruby", text);
    let units = |part: &str| {
        let at = text.find(part).unwrap_or_default();
        text[..at].encode_utf16().count()
    };
    assert!(
        errors
            .iter()
            .any(|e| e.symbol == ")" && e.from == units(") 1")),
        "{errors:?}"
    );
    assert!(errors.iter().all(|e| e.from >= units("x =")), "{errors:?}");
}

#[test]
fn ruby_bodies_that_go_on_in_the_next_line_are_not_marked() {
    for body in [
        "foo(\n    1,\n    2\n  )",
        "if x\n    1\n  else\n    2\n  end",
        "@a ||= begin\n    1\n  end",
        "[\n    1,\n  ]",
        "\"one\n  two\"",
    ] {
        let text = format!("class C\n  def a = {body}\n\n  def b\n    1\n  end\nend\n");
        assert_eq!(check("ruby", &text), vec![], "{body}");
    }
    let text = "x = \"def a = puts 1, 2\"\n# def a = puts 1, 2\n";
    assert_eq!(check("ruby", text), vec![]);
}
