// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! cmark's pathological inputs: each must parse in time that grows in
//! proportion to its size.

use std::time::{Duration, Instant};

use super::{parse, Extensions};
use crate::write::{write_html, WriteOptions};

fn cases() -> Vec<(&'static str, String)> {
    let n = 30_000;
    vec![
        (
            "nested strong emph",
            format!("{}b{}", "*a **a ".repeat(n), " a** a*".repeat(n)),
        ),
        ("many emph closers with no openers", "a_ ".repeat(n)),
        ("many emph openers with no closers", "_a ".repeat(n)),
        ("many link closers with no openers", "a]".repeat(n)),
        ("many link openers with no closers", "[a".repeat(n)),
        ("mismatched openers and closers", "*a_ ".repeat(n)),
        (
            "openers and closers multiple of 3",
            format!("a**b{}", "c* ".repeat(n)),
        ),
        ("link openers and emph closers", "[ a_".repeat(n)),
        ("pattern [ (]( repeated", "[ (](".repeat(n)),
        ("pattern ![[]() repeated", "![[]()".repeat(n)),
        (
            "nested brackets",
            format!("{}a{}", "[".repeat(n), "]".repeat(n)),
        ),
        ("nested block quotes", format!("{}a", "> ".repeat(n))),
        (
            "deeply nested lists",
            (0..1000)
                .map(|i| format!("{}* a\n", "  ".repeat(i)))
                .collect(),
        ),
        ("U+0000 in input", "abc\u{0}de\u{0}".repeat(n)),
        (
            "backticks",
            (1..3000).map(|i| format!("e{}", "`".repeat(i))).collect(),
        ),
        ("unclosed links A", "[a](<b".repeat(n)),
        ("unclosed links B", "[a](b".repeat(n)),
        ("unclosed comments", format!("</{}", "<!--".repeat(n))),
        ("unclosed declarations", "a <!A ".repeat(n)),
        ("unclosed processing instructions", "a <?".repeat(n)),
        ("unclosed CDATA", "a <![CDATA[".repeat(n)),
        ("many attributes", format!("<a{}", " a=1".repeat(n))),
        (
            "reference map expansion",
            format!("[a]: <{}>\n{}", "x".repeat(10), "[a][a]".repeat(n)),
        ),
        (
            "many references",
            (0..n).map(|i| format!("[r{i}]: u\n")).collect::<String>() + "[r1]",
        ),
        ("link titles", "[a](b \"".repeat(n)),
        ("many entities", "&a".repeat(n)),
        ("dollars", "$$a $".repeat(n)),
        ("single dollars", "$a \\$".repeat(n)),
        ("inline footnotes", "^[".repeat(n)),
        ("footnote references", "[^a".repeat(n)),
        ("strikethrough", "~~a ~".repeat(n)),
        ("autolinks", "www.a.com/(".repeat(n)),
        ("emails", "a@".repeat(n)),
        (
            "table columns",
            format!("{}\n{}\n", "|a".repeat(n), "|-".repeat(n)),
        ),
        ("table rows", format!("a|b\n-|-\n{}", "a|b|c|d\n".repeat(n))),
        (
            "nested lists and quotes",
            format!("{}a", "- > ".repeat(5_000)),
        ),
        ("blank lines in lists", format!("- a\n{}", "\n".repeat(n))),
        ("long line", "a ".repeat(5 * n)),
        ("shortcodes", ":a".repeat(n)),
    ]
}

/// Each case is read and written well inside a budget that a reader whose
/// time grew with the square of the input would overrun many times over,
/// and nothing overflows the stack however deep the nesting.
#[test]
fn each_in_linear_time() {
    let budget = Duration::from_secs(3);
    for (name, source) in cases() {
        let start = Instant::now();
        let html = write_html(&parse(&source, Extensions::all()), WriteOptions::default());
        let took = start.elapsed();
        assert!(took < budget, "{name} took {took:?}");
        assert!(!html.is_empty(), "{name}");
    }
}

/// Deep nesting is kept whole, not cut off.
#[test]
fn deep_nesting_is_kept() {
    let n = 10_000;
    let html = write_html(
        &parse(&format!("{}a", "> ".repeat(n)), Extensions::all()),
        WriteOptions::default(),
    );
    assert_eq!(html.matches("<blockquote>").count(), n);
    let html = write_html(
        &parse(
            &format!("{}a{}", "[".repeat(n), "]".repeat(n)),
            Extensions::all(),
        ),
        WriteOptions::default(),
    );
    assert_eq!(
        html,
        format!("<p>{}a{}</p>\n", "[".repeat(n), "]".repeat(n))
    );
    let html = write_html(
        &parse(
            &format!("{}b{}", "*a ".repeat(n), " a*".repeat(n)),
            Extensions::all(),
        ),
        WriteOptions::default(),
    );
    assert_eq!(html.matches("<em>").count(), n);
}

/// A Markdown file of about 5 MB with every construct the preview uses,
/// rendered whole (images and links checked too), for a timing in release:
/// `cargo test --release -p kernkraft-markdown --lib five_megabytes --
/// --ignored --nocapture`. It must take well under a second.
#[test]
#[ignore = "timing, run by hand in release"]
fn five_megabytes() {
    let part = "# Section heading with *emphasis*\n\n\
        A paragraph with **strong**, `code`, a [link](https://example.com \"title\"), \
        an image ![alt](pic.png), www.example.org, ~~struck~~, $x^2$ and :smile:.\n\
        A second line with a footnote[^n] and an inline one^[note *here*].\n\n\
        > [!NOTE]\n> An alert with a list:\n> - one\n> - two\n\n\
        1. First\n2. Second\n   - [ ] task\n   - [x] done\n\n\
        | a | b | c |\n|:--|:-:|--:|\n| 1 | 2 | 3 |\n| 4 | 5 | 6 |\n\n\
        ```rust\nfn main() {\n    println!(\"hi\");\n}\n```\n\n\
        $$\nE = mc^2\n$$\n\n<div>raw html</div>\n\n---\n\n";
    let mut source = String::new();
    while source.len() < 5 * 1024 * 1024 {
        source.push_str(part);
    }
    source.push_str("[^n]: The note.\n");
    let start = Instant::now();
    let html = match crate::render(&source, None, &crate::Limits::default()) {
        Ok(rendered) => rendered.body,
        Err(err) => panic!("{err}"),
    };
    let took = start.elapsed();
    println!(
        "{} bytes in, {} bytes out, {took:?}",
        source.len(),
        html.len()
    );
    assert!(took < Duration::from_secs(1), "{took:?}");
}
