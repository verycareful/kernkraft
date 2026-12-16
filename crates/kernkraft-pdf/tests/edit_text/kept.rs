// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The codes an edit in the page's own font takes (`src/edit_text/kept.rs`):
//! a character the block keeps is shown by the code that showed it, whatever
//! other code of the font gives the same character.
//!
//! In the fonts here `\big` and `\Big` parentheses of TeX are both `(`: code
//! `A` is `parenleftbig`, 500 wide, and code `B` `parenleftBig`, 700 wide.

use super::*;
use kernkraft_pdf::{edit_text, Edited, TextEdit};

/// Codes `A` to `E`: two sizes of `(`, `)`, `a` and a space 300 wide.
const BRACKETS: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /ABCDEF+CMEX10 /FirstChar 65 \
     /LastChar 69 /Widths [500 700 500 500 300] /Encoding << /Differences \
     [65 /parenleftbig /parenleftBig /parenrightbig /a /space] >> >>";

/// The block of a page that shows `codes` in `font`, edited to `text`.
fn edited(font: &str, codes: &str, text: &str) -> Edited {
    let fixture = build(
        &format!("BT /F2 10 Tf 100 700 Td ({codes}) Tj ET"),
        "/F2 61 0 R",
        "",
        None,
        &[(61, font.as_bytes())],
    );
    let doc = fixture.open();
    let block = doc.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    edit_text(&doc, 1, &block, &TextEdit::new(text), &NoProgress).unwrap()
}

/// The strings the new text object of an edit shows, joined.
fn shown(edited: &Edited) -> String {
    let content = super::edit::content(&edited.document);
    let new = &content[content.rfind(" BT ").unwrap()..];
    new.split('(')
        .skip(1)
        .map(|part| part.split(')').next().unwrap())
        .collect()
}

#[test]
fn a_kept_character_keeps_its_code_where_another_code_gives_it_too() {
    assert_eq!(shown(&edited(BRACKETS, "B", "(")), "B");
}

/// A character typed new takes the code the block shows it with.
#[test]
fn a_new_character_takes_the_blocks_code() {
    assert_eq!(shown(&edited(BRACKETS, "B", "((")), "BB");
}

/// `parenleftbig` is the font's first `(`, so a new one beside a kept
/// `parenleftBig` is it when the block shows both.
#[test]
fn a_block_with_both_codes_keeps_each_where_it_was() {
    assert_eq!(shown(&edited(BRACKETS, "BDA", "(a(")), "BDA");
    assert_eq!(shown(&edited(BRACKETS, "BDA", "a(a(")), "DBDA");
    assert_eq!(shown(&edited(BRACKETS, "BDA", "(aa(")), "BDDA");
    assert_eq!(shown(&edited(BRACKETS, "BDA", "(a(a")), "BDAD");
    assert_eq!(shown(&edited(BRACKETS, "BDA", "a(")), "DA");
    assert_eq!(shown(&edited(BRACKETS, "BDA", "((")), "BA");
}

/// The XY-pic tips `d41` and `d47` are both U+2192.
#[test]
fn an_arrow_tip_is_not_redrawn_at_another_angle() {
    let tips = "<< /Type /Font /Subtype /Type1 /BaseFont /ABCDEF+XYATIP-Medium \
                /FirstChar 65 /LastChar 66 /Widths [500 700] /Encoding << /Differences \
                [65 /d41 /d47] >> >>";
    assert_eq!(shown(&edited(tips, "B", "\u{2192}\u{2192}")), "BB");
}

/// The block is as wide as two `parenleftBig`, 14 points, so `a (` set
/// with one (5 + 3 + 7) breaks after the space (UAX #14, LB18), where with
/// `parenleftbig` (5 + 3 + 5) it would not.
#[test]
fn lines_are_broken_by_the_width_of_the_code_that_shows_each_character() {
    assert_eq!(edited(BRACKETS, "BB", "a (").lines, 2);
}

/// The block shows `parenleftBig` twice and `parenleftbig` once, 19 points.
/// `a ((` keeps the last two, 5 + 3 + 7 + 5, which breaks; the font's first
/// `(` for both would fit.
#[test]
fn lines_are_broken_by_the_width_of_each_kept_code() {
    let edited = edited(BRACKETS, "BBA", "a ((");
    assert_eq!(edited.lines, 2);
    assert_eq!(shown(&edited), "DBA");
}
