// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The source spans. The cases of Kern Android's MarkdownHighlighterTest
//! come first, as each names the text a kind covers; the rest are what the
//! parser knows and a line-by-line colouring cannot.

use super::{source_spans, SpanKind};
use SpanKind::{
    Code, CodeBlock, Emphasis, FrontMatter, Heading, Html, Image, Link, ListMarker, Math, Quote,
    Rule, Strikethrough, Strong, Url,
};

/// Each span as the text it covers and its kind.
fn kinds(text: &str) -> Vec<(&str, SpanKind)> {
    source_spans(text)
        .into_iter()
        .map(|s| (&text[s.start..s.end], s.kind))
        .collect()
}

fn has(text: &str, piece: &str, kind: SpanKind) -> bool {
    kinds(text).contains(&(piece, kind))
}

#[test]
fn heading_covers_the_whole_line() {
    assert_eq!(kinds("## Install"), [("## Install", Heading)]);
}

#[test]
fn hash_without_space_is_not_a_heading() {
    assert!(kinds("#hashtag").iter().all(|&(_, k)| k != Heading));
}

#[test]
fn inline_marks_are_found() {
    let text = "a **b** *c* ~~d~~ `e` [f](g) $x$ <kbd>";
    for (piece, kind) in [
        ("**b**", Strong),
        ("*c*", Emphasis),
        ("~~d~~", Strikethrough),
        ("`e`", Code),
        ("[f](g)", Link),
        ("$x$", Math),
        ("<kbd>", Html),
    ] {
        assert!(has(text, piece, kind), "{piece}: {:?}", kinds(text));
    }
}

#[test]
fn markup_inside_inline_code_is_not_coloured() {
    assert_eq!(kinds("`**not bold**`"), [("`**not bold**`", Code)]);
}

#[test]
fn fenced_code_is_one_span_and_its_contents_are_ignored() {
    let text = "intro\n```kotlin\n# not a heading\n**x**\n```\nafter **y**";
    assert_eq!(
        kinds(text),
        [
            ("```kotlin\n# not a heading\n**x**\n```", CodeBlock),
            ("**y**", Strong),
        ]
    );
}

#[test]
fn unclosed_fence_runs_to_the_end() {
    assert_eq!(kinds("```\ncode"), [("```\ncode", CodeBlock)]);
}

#[test]
fn list_markers_and_task_boxes_are_marked() {
    assert_eq!(kinds("- [x] done").first(), Some(&("- [x]", ListMarker)));
    assert_eq!(kinds("12. twelfth").first(), Some(&("12.", ListMarker)));
}

#[test]
fn quote_and_rule_are_marked() {
    assert_eq!(kinds("> said").first(), Some(&("> said", Quote)));
    assert_eq!(kinds("---"), [("---", Rule)]);
}

#[test]
fn spans_are_in_order_outer_first_and_nest() {
    let text = "> **[a *b*](c)**\n";
    assert_eq!(
        kinds(text),
        [
            ("> **[a *b*](c)**", Quote),
            ("**[a *b*](c)**", Strong),
            ("[a *b*](c)", Link),
            ("*b*", Emphasis),
        ]
    );
}

#[test]
fn inline_syntax_lands_on_the_source_in_containers_and_lazy_lines() {
    // The second line of the item's paragraph is indented further, the
    // third is a lazy line of the quote's: each piece is still found where
    // it is written.
    let text = "- one `a`\n      two *b*\n> x\nlazy **c**\n";
    for (piece, kind) in [("`a`", Code), ("*b*", Emphasis), ("**c**", Strong)] {
        assert!(has(text, piece, kind), "{piece}: {:?}", kinds(text));
    }
}

#[test]
fn emphasis_across_lines_and_partial_runs() {
    let text = "***both*** and *one\ntwo*\n";
    let found = kinds(text);
    assert!(found.contains(&("***both***", Emphasis)), "{found:?}");
    assert!(found.contains(&("**both**", Strong)), "{found:?}");
    assert!(found.contains(&("*one\ntwo*", Emphasis)), "{found:?}");
}

#[test]
fn headings_setext_and_atx_with_closing_hashes() {
    let text = "Title *x*\n=====\n\n### Three `c` ###\n";
    let found = kinds(text);
    assert!(found.contains(&("Title *x*\n=====", Heading)), "{found:?}");
    assert!(found.contains(&("*x*", Emphasis)), "{found:?}");
    assert!(found.contains(&("### Three `c` ###", Heading)), "{found:?}");
    assert!(found.contains(&("`c`", Code)), "{found:?}");
}

#[test]
fn addresses_images_and_raw_html_blocks() {
    let text = "See https://example.org/a and <https://example.org/b>.\n\n![alt](p.png)\n\n<div>\nraw\n</div>\n";
    let found = kinds(text);
    assert!(found.contains(&("https://example.org/a", Url)), "{found:?}");
    assert!(
        found.contains(&("<https://example.org/b>", Url)),
        "{found:?}"
    );
    assert!(found.contains(&("![alt](p.png)", Image)), "{found:?}");
    assert!(found.contains(&("<div>\nraw\n</div>", Html)), "{found:?}");
    // The address inside the autolink is not found twice.
    assert_eq!(
        found.iter().filter(|(_, k)| *k == Url).count(),
        2,
        "{found:?}"
    );
}

#[test]
fn front_matter_maths_block_and_offsets_after_it() {
    let text = "---\ntitle: x\n---\n\n```math\na^2\n```\n\n*e*\n";
    let found = kinds(text);
    assert_eq!(found[0], ("---\ntitle: x\n---", FrontMatter));
    assert!(
        found.contains(&("```math\na^2\n```", CodeBlock)),
        "{found:?}"
    );
    assert!(found.contains(&("*e*", Emphasis)), "{found:?}");
}

#[test]
fn offsets_are_bytes_of_the_source_with_multibyte_text_crlf_a_bom_and_nul() {
    let text = "\u{feff}# \u{1F600} h\r\n\r\n\u{e9}\0 *\u{4e2d}*\r\n";
    let found = kinds(text);
    assert!(found.contains(&("# \u{1F600} h", Heading)), "{found:?}");
    assert!(found.contains(&("*\u{4e2d}*", Emphasis)), "{found:?}");
}

#[test]
fn malformed_input_never_panics() {
    for text in [
        "",
        "\n",
        "*",
        "**",
        "`",
        "[",
        "](",
        "<",
        "$",
        "$$",
        "> ",
        "- ",
        "1.",
        "---",
        "~~~",
        "\0",
        "\u{feff}",
        "| a |\n| - |\n| \\| |",
        "[^1]\n\n[^1]: x",
        "^[inline *note*]",
        "- [ ]",
    ] {
        let _ = source_spans(text);
    }
}

#[test]
fn a_large_document_is_read_once_through() {
    // 20 000 blocks with inline syntax and addresses: each block reads only
    // its own marks, so this stays linear.
    let block = "Para **b** `c` https://example.org/x [l](u) *e*\n\n";
    let text = block.repeat(20_000);
    let found = source_spans(&text);
    // Strong, code, address, link and emphasis in each.
    assert_eq!(found.len(), 20_000 * 5);
}

/// The seconds `source_spans` takes on `text`.
fn seconds(text: &str) -> f64 {
    let started = std::time::Instant::now();
    let _ = source_spans(text);
    started.elapsed().as_secs_f64()
}

#[test]
fn many_nul_characters_stay_linear() {
    // Each NUL is cleaned to three bytes; mapping offsets back looks each one
    // up, so four times the text takes about four times as long.
    let doc = |n: usize| "\0*a* ".repeat(n);
    let small = seconds(&doc(20_000)).max(0.005);
    let large = seconds(&doc(80_000));
    assert!(large / small < 8.0, "{small} s, then {large} s");
}

#[test]
fn offsets_after_nul_characters_land_on_the_source() {
    let text = "\0*a*\0 `c`";
    let found = kinds(text);
    assert!(found.contains(&("*a*", SpanKind::Emphasis)), "{found:?}");
    assert!(found.contains(&("`c`", SpanKind::Code)), "{found:?}");
}
