// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The HTML body for each construct the preview supports.
//!
//! Expectations are derived from the CommonMark 0.31.2 and GFM 0.29
//! specifications (the example a test follows is named in its doc comment),
//! from GitHub's documented behaviour for alerts, footnotes, maths and emoji,
//! and from the cases of Kern Android's `MarkdownRendererTest`.

mod common;

use common::{attr, body, opening_tags, rendered, without_sourcepos};

/// GFM 0.29 example 198 (a table), shortened to one-letter cells: three lines,
/// the widest nine columns, so the table spans 1:1 to 3:9.
#[test]
fn table_has_sourcepos() {
    let html = body("| a | b |\n| - | - |\n| c | d |\n");
    assert!(
        html.contains("<table data-sourcepos=\"1:1-3:9\">"),
        "{html}"
    );
    let plain = without_sourcepos(&html);
    assert!(plain.contains("<th>a</th>"), "{plain}");
    assert!(plain.contains("<td>d</td>"), "{plain}");
}

/// GFM 0.29 example 199: the delimiter row sets each column's alignment.
#[test]
fn table_alignment() {
    let html = without_sourcepos(&body("| abc | defghi |\n:-: | -----------:\nbar | baz\n"));
    assert!(html.contains("<th align=\"center\">abc</th>"), "{html}");
    assert!(html.contains("<th align=\"right\">defghi</th>"), "{html}");
    assert!(html.contains("<td align=\"right\">baz</td>"), "{html}");
}

/// GFM 0.29 example 279: an unchecked and a checked task, both disabled.
#[test]
fn task_list() {
    let html = without_sourcepos(&body("- [ ] foo\n- [x] bar\n"));
    let inputs = opening_tags(&html, "input");
    assert_eq!(inputs.len(), 2, "{html}");
    for input in &inputs {
        assert_eq!(attr(input, "type"), Some("checkbox"), "{input}");
        assert_eq!(attr(input, "disabled"), Some(""), "{input}");
    }
    assert_eq!(attr(inputs[0], "checked"), None, "{}", inputs[0]);
    assert_eq!(attr(inputs[1], "checked"), Some(""), "{}", inputs[1]);
}

/// GFM 0.29 example 491: strikethrough.
#[test]
fn strikethrough() {
    let html = without_sourcepos(&body("~~Hi~~ Hello, world!\n"));
    assert!(
        html.contains("<p><del>Hi</del> Hello, world!</p>"),
        "{html}"
    );
}

/// GFM 0.29 example 621: an extended `www.` autolink gets `http://`.
#[test]
fn www_autolink() {
    let html = without_sourcepos(&body("www.commonmark.org\n"));
    assert!(
        html.contains("<a href=\"http://www.commonmark.org\">www.commonmark.org</a>"),
        "{html}"
    );
}

/// GitHub's alert syntax: a quote whose first line is `[!NOTE]`.
#[test]
fn alert_note() {
    let html = body("> [!NOTE]\n> n\n");
    let divs = opening_tags(&html, "div");
    assert_eq!(divs.len(), 1, "{html}");
    assert_eq!(
        attr(divs[0], "class"),
        Some("markdown-alert markdown-alert-note"),
        "{html}"
    );
    assert!(
        html.contains("<p class=\"markdown-alert-title\">Note</p>"),
        "{html}"
    );
    assert!(opening_tags(&html, "blockquote").is_empty(), "{html}");
}

/// Kern Android's alert case: the type is the warning class and title.
#[test]
fn alert_warning() {
    let html = body("> [!WARNING]\n> Careful.\n");
    assert!(
        html.contains("markdown-alert markdown-alert-warning"),
        "{html}"
    );
    assert!(
        html.contains("<p class=\"markdown-alert-title\">Warning</p>"),
        "{html}"
    );
}

/// CommonMark 0.31.2 example 62 (`# foo`) with GitHub's heading ids: the id
/// is the heading text in lower case, with spaces as hyphens.
#[test]
fn heading_anchor() {
    let html = body("# Head\n\n## Getting Started\n");
    assert!(html.contains("id=\"head\""), "{html}");
    assert!(html.contains("id=\"getting-started\""), "{html}");
}

/// GitHub's footnotes: the reference links to the note, the note to the
/// reference.
#[test]
fn footnote() {
    let html = without_sourcepos(&body("Text[^1].\n\n[^1]: Note.\n"));
    assert!(html.contains("href=\"#fn-1\""), "{html}");
    assert!(html.contains("<li id=\"fn-1\">"), "{html}");
    assert!(html.contains("Note."), "{html}");
}

/// An inline footnote `^[...]` gives a reference in the text and its note in
/// the footnote section after the body.
#[test]
fn inline_footnote() {
    let html = without_sourcepos(&body("a^[note]\n"));
    let reference = html
        .find("<sup class=\"footnote-ref\">")
        .unwrap_or(usize::MAX);
    let section = html
        .find("<section class=\"footnotes\"")
        .unwrap_or(usize::MAX);
    assert!(reference < section && section < html.len(), "{html}");
    let note = html[section..].find("note").map(|at| at + section);
    assert!(note.is_some(), "{html}");
    assert!(
        !html[..section].contains(">note"),
        "the note is not in the text: {html}"
    );
}

/// GitHub's maths: `$...$` is inline maths and a `math` fence display maths;
/// both mean the page needs KaTeX.
#[test]
fn math_flags() {
    let inline = rendered("$x^2$\n");
    let spans = opening_tags(&inline.body, "span");
    assert!(
        spans
            .iter()
            .any(|span| attr(span, "data-math-style") == Some("inline")),
        "{}",
        inline.body
    );
    assert!(inline.body.contains(">x^2</span>"), "{}", inline.body);
    assert!(inline.has_math && !inline.has_code && !inline.has_mermaid);

    let fence = rendered("```math\nx^2\n```\n");
    let codes = opening_tags(&fence.body, "code");
    assert!(
        codes
            .iter()
            .any(|code| attr(code, "class") == Some("language-math")),
        "{}",
        fence.body
    );
    assert!(fence.has_math && !fence.has_code && !fence.has_mermaid);
}

/// `$$...$$` is display maths.
#[test]
fn display_math() {
    let math = rendered("$$\\frac{1}{2}$$\n");
    let spans = opening_tags(&math.body, "span");
    assert!(
        spans
            .iter()
            .any(|span| attr(span, "data-math-style") == Some("display")),
        "{}",
        math.body
    );
    assert!(math.has_math);
}

/// GitHub's rules for `$`: inline maths may not open with a space or close
/// after one, and a closing `$` before a digit does not close, so prices stay
/// text (Kern Android's case).
#[test]
fn prices_stay_text() {
    let text = rendered("It costs $5 and $10. Also $ spaced $.\n");
    assert!(!text.has_math, "{}", text.body);
    assert!(text.body.contains("It costs $5 and $10."), "{}", text.body);
}

/// A `$` inside a code span is code (CommonMark 0.31.2 section 6.1: code
/// spans bind tighter than any other inline).
#[test]
fn dollars_in_code_are_code() {
    let code = rendered("`$HOME` and `$x$`\n");
    assert!(!code.has_math, "{}", code.body);
    let plain = without_sourcepos(&code.body);
    assert!(plain.contains("<code>$HOME</code>"), "{plain}");
    assert!(plain.contains("<code>$x$</code>"), "{plain}");
}

/// A `mermaid` fence is a diagram; any other named fence is code the page
/// colours; a fence with no name is neither.
#[test]
fn mermaid_flag() {
    let diagram = rendered("```mermaid\ngraph LR\nA-->B\n```\n");
    assert!(diagram.has_mermaid && !diagram.has_code && !diagram.has_math);
    let codes = opening_tags(&diagram.body, "code");
    assert!(
        codes
            .iter()
            .any(|code| attr(code, "class") == Some("language-mermaid")),
        "{}",
        diagram.body
    );
    assert!(diagram.body.contains("A--&gt;B"), "{}", diagram.body);

    let code = rendered("```rust\nlet x = 1 < 2;\n```\n");
    assert!(code.has_code && !code.has_mermaid && !code.has_math);
    assert!(code.body.contains("let x = 1 &lt; 2;"), "{}", code.body);

    let plain = rendered("```\nplain\n```\n");
    assert!(
        !plain.has_code && !plain.has_mermaid && !plain.has_math,
        "{}",
        plain.body
    );
}

/// A document of headings and text needs none of the page's scripts.
#[test]
fn plain_document_needs_no_scripts() {
    let plain = rendered("# Hi\n\nJust text.\n");
    assert!(!plain.has_math && !plain.has_code && !plain.has_mermaid);
    assert!(plain.problems.is_empty());
}

/// GitHub's emoji shortcodes: a known name becomes its emoji, an unknown one
/// and a time of day stay as written.
#[test]
fn shortcode() {
    let html = body(":smile:\n");
    assert!(html.contains('\u{1F604}'), "{html}");
    let html = body("Ship it :rocket: :+1: but :not_an_emoji: and 10:30:00\n");
    assert!(
        html.contains("Ship it \u{1F680} \u{1F44D} but :not_an_emoji: and 10:30:00"),
        "{html}"
    );
}

/// A shortcode is never found inside a URL with a port (Kern Android's case).
#[test]
fn shortcode_spares_urls() {
    let html = without_sourcepos(&body("See https://example.com:8080/path\n"));
    assert!(
        html.contains("<a href=\"https://example.com:8080/path\">"),
        "{html}"
    );
}

/// CommonMark 0.31.2 section 4.6 and 6.6: raw HTML passes through unchanged,
/// handlers included; isolating it is the page's work.
#[test]
fn raw_html_passes() {
    let html = body("<b onclick=\"x()\">raw</b>\n");
    assert!(html.contains("<b onclick=\"x()\">raw</b>"), "{html}");
    let html = body(
        "<details>\n<summary>More</summary>\n\nInside\n\n</details>\n\nPress <kbd>Ctrl</kbd>\n",
    );
    assert!(
        html.contains("<details>\n<summary>More</summary>"),
        "{html}"
    );
    assert!(html.contains("<kbd>Ctrl</kbd>"), "{html}");
}

/// Every block carries its source lines for scroll sync.
#[test]
fn blocks_have_sourcepos() {
    let html = body("# H\n\ntext\n\n- a\n");
    let sourcepos = |tag: &str| {
        opening_tags(&html, tag)
            .first()
            .and_then(|t| attr(t, "data-sourcepos"))
    };
    assert_eq!(sourcepos("h1"), Some("1:1-1:3"), "{html}");
    assert_eq!(sourcepos("p"), Some("3:1-3:4"), "{html}");
    assert_eq!(sourcepos("ul"), Some("5:1-5:3"), "{html}");
    assert_eq!(sourcepos("li"), Some("5:1-5:3"), "{html}");
}

/// Malformed input never panics: 2 000 strings of random bytes, read as UTF-8
/// with replacement characters, all render.
#[test]
fn malformed_never_panics() {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    // Markdown punctuation is over-weighted so that the bytes open blocks and
    // inlines often, not only text.
    const MARKS: &[u8] = b"#>-*_`~[]()!|:$^\\<\n \t1.";
    for _ in 0..2_000 {
        let len = (next() % 200) as usize;
        let bytes: Vec<u8> = (0..len)
            .map(|_| {
                let roll = next();
                if roll % 3 == 0 {
                    (roll >> 8) as u8
                } else {
                    MARKS[(roll >> 8) as usize % MARKS.len()]
                }
            })
            .collect();
        let source = String::from_utf8_lossy(&bytes);
        let _ = rendered(&source);
    }
}
