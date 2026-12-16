// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! New text set in a face of the list is shaped: joining forms, reordering,
//! mark positions, kerning and ligatures (OpenType 1.9 `GSUB` and `GPOS`),
//! and reads back as it was typed (ISO 32000-1, 9.10).
//!
//! The faces are synthetic. Every glyph has an advance of its own, so the
//! width of a character's box says which glyph drew it, and its left edge
//! where that glyph stands. The block replaced is `Hello` in Courier at 10
//! points from x = 100: it is 30 points wide, so a right-to-left line ends
//! at x = 130.

use std::cell::Cell;

use super::layout_tables::{kern_pair, ligature, mark_to_base, single, Layout};
use super::*;
use fontkit::sfnt::{self, Glyph, Instance, Move, SfntSpec, Variable};
use kernkraft_font::FontList;
use kernkraft_pdf::content::{Context, Device, InterpretOptions, Interpreter, TextRun};
use kernkraft_pdf::doc::Document;
use kernkraft_pdf::text::TextChar;
use kernkraft_pdf::{
    add_text, delete_text_block, edit_text, Follow, NewText, PdfError, TextEdit, TextStyle,
};

const BEH: char = '\u{0628}';
const KA: char = '\u{0915}';
const I_MATRA: char = '\u{093F}';
const ACUTE: char = '\u{0301}';

/// Points across the page, for a fraction of its width.
const PAGE_WIDTH: f64 = 612.0;
/// Positions are compared to within this many points: the advances are whole
/// thousandths at 10 points, and the stream's numbers are rounded.
const NEAR: f64 = 0.01;

/// A face named `family` with `glyphs` (`(character or none, advance)`;
/// glyph 0 is `.notdef`, so the first listed is glyph 1) and the tables
/// given.
fn face(
    family: &'static str,
    glyphs: &[(Option<char>, u16)],
    gsub: Option<Layout>,
    gpos: Option<Layout>,
) -> Vec<u8> {
    let square = vec![vec![
        (0, 0, true),
        (100, 0, true),
        (100, 100, true),
        (0, 100, true),
    ]];
    let mut all = vec![Glyph {
        name: ".notdef",
        advance: 500,
        contours: vec![],
    }];
    let mut unicode = Vec::new();
    for &(c, advance) in glyphs {
        if let Some(c) = c {
            unicode.push((
                u16::try_from(u32::from(c)).unwrap(),
                u16::try_from(all.len()).unwrap(),
            ));
        }
        all.push(Glyph {
            name: "glyph",
            advance,
            contours: if c == Some(' ') {
                vec![]
            } else {
                square.clone()
            },
        });
    }
    unicode.sort_unstable();
    let mut spec = SfntSpec::new(all);
    spec.unicode = unicode;
    spec.family = family;
    spec.full = family;
    spec.postscript = family;
    let mut font = sfnt::build(&spec);
    let add: Vec<([u8; 4], Vec<u8>)> = [(*b"GSUB", gsub), (*b"GPOS", gpos)]
        .into_iter()
        .filter_map(|(tag, table)| table.map(|table| (tag, table.build())))
        .collect();
    if !add.is_empty() {
        font = sfnt::retable(&font, [0, 1, 0, 0], &[], add);
    }
    font
}

/// The joining forms of BEH: glyph 1 is the letter alone (500), 2 initial
/// (510), 3 medial (520), 4 final (530).
fn arabic_face() -> Vec<u8> {
    face(
        "Joining",
        &[(Some(BEH), 500), (None, 510), (None, 520), (None, 530)],
        Some(Layout {
            scripts: vec![*b"arab"],
            features: vec![
                (*b"init", single(&[(1, 2)])),
                (*b"medi", single(&[(1, 3)])),
                (*b"fina", single(&[(1, 4)])),
            ],
        }),
        None,
    )
}

/// `A`, `V`, `f`, `i` (600 each) and the ligature of `f` and `i` (800);
/// `A` before `V` is drawn in 100 less.
fn latin_face() -> Vec<u8> {
    face(
        "Kerned",
        &[
            (Some('A'), 600),
            (Some('V'), 600),
            (Some('f'), 600),
            (Some('i'), 600),
            (None, 800),
        ],
        Some(Layout {
            scripts: vec![*b"latn", *b"DFLT"],
            features: vec![(*b"liga", ligature(3, 4, 5))],
        }),
        Some(Layout {
            scripts: vec![*b"latn", *b"DFLT"],
            features: vec![(*b"kern", kern_pair(1, 2, -100))],
        }),
    )
}

/// `e` (600) and a combining acute (no advance), which a mark anchor puts
/// 900 units above the baseline: further than half an em.
fn marked_face() -> Vec<u8> {
    face(
        "Marked",
        &[(Some('e'), 600), (Some(ACUTE), 0)],
        None,
        Some(Layout {
            scripts: vec![*b"latn", *b"DFLT"],
            features: vec![(*b"mark", mark_to_base(1, (300, 900), 2, (0, 0)))],
        }),
    )
}

/// KA (600) and the vowel sign I (250), which Devanagari shaping puts before
/// the consonant it follows.
fn indic_face() -> Vec<u8> {
    face(
        "Indic",
        &[(Some(KA), 600), (Some(I_MATRA), 250), (Some(' '), 300)],
        Some(Layout {
            scripts: vec![*b"dev2"],
            features: vec![],
        }),
        None,
    )
}

fn list_of(dir: &tempfile::TempDir, font: Vec<u8>) -> FontList {
    let path = dir.path().join("face.ttf");
    std::fs::write(&path, font).unwrap();
    FontList::index(&[path], &NoProgress).unwrap()
}

/// `content`'s first block replaced by `text`, set in the one face of the
/// list, whose family is `family`: the block's own font, Courier, would
/// otherwise take the Latin letters.
fn edited_in(
    content: &str,
    font: Vec<u8>,
    family: Option<&str>,
    text: &str,
) -> Result<Document, PdfError> {
    let dir = tempfile::tempdir().unwrap();
    let list = list_of(&dir, font);
    let doc = one_page(content).open();
    let block = doc.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    let mut edit = TextEdit::new(text).with_fonts(&list);
    if let Some(family) = family {
        edit = edit.with_style(TextStyle::default().with_family(family));
    }
    edit_text(&doc, 1, &block, &edit, &NoProgress).map(|edited| edited.document)
}

fn edited_from(content: &str, font: Vec<u8>, text: &str) -> Result<Document, PdfError> {
    edited_in(content, font, None, text)
}

const HELLO: &str = "BT /F1 10 Tf 100 700 Td (Hello) Tj ET";

fn edited(font: Vec<u8>, text: &str) -> Document {
    edited_from(HELLO, font, text).unwrap()
}

/// The characters of the one block of the page, in logical order, without
/// the textless ones.
fn characters(document: &Document) -> Vec<TextChar> {
    let page = document.text_page(1, &NoProgress).unwrap();
    assert_eq!(page.blocks.len(), 1, "{:?}", page.blocks);
    assert_eq!(page.blocks[0].lines.len(), 1, "{:?}", page.blocks[0].lines);
    page.blocks[0].lines[0]
        .chars
        .iter()
        .filter(|ch| !ch.text.is_empty())
        .cloned()
        .collect()
}

/// Each character as `(text, left edge, width)` in points.
fn placed(document: &Document) -> Vec<(String, f64, f64)> {
    characters(document)
        .into_iter()
        .map(|ch| {
            (
                ch.text,
                ch.rect.left * PAGE_WIDTH,
                (ch.rect.right - ch.rect.left) * PAGE_WIDTH,
            )
        })
        .collect()
}

#[track_caller]
fn assert_placed(document: &Document, expected: &[(&str, f64, f64)]) {
    let found = placed(document);
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for ((text, left, width), (want, x, w)) in found.iter().zip(expected) {
        assert_eq!(text, want, "{found:?}");
        assert!((left - x).abs() < NEAR, "{text}: left {left}, not {x}");
        assert!((width - w).abs() < NEAR, "{text}: width {width}, not {w}");
    }
}

/// How many glyphs the page shows.
fn glyphs_shown(document: &Document) -> usize {
    struct Count<'a>(&'a Cell<usize>);
    impl Device for Count<'_> {
        fn text(&mut self, _ctx: &Context<'_>, run: &TextRun) {
            self.0.set(self.0.get() + run.glyphs.len());
        }
    }
    let count = Cell::new(0);
    let page = document.page(1).unwrap();
    Interpreter::new(document, InterpretOptions::default())
        .unwrap()
        .run_page(&page, &mut Count(&count), &NoProgress)
        .unwrap();
    count.get()
}

#[test]
fn joining_letters_take_their_contextual_forms_from_the_right() {
    // Three BEH: initial, medial, final, the first rightmost.
    let document = edited(arabic_face(), &format!("{BEH}{BEH}{BEH}"));
    let beh = BEH.to_string();
    assert_placed(
        &document,
        &[
            (&beh, 130.0 - 5.1, 5.1),
            (&beh, 130.0 - 5.1 - 5.2, 5.2),
            (&beh, 130.0 - 5.1 - 5.2 - 5.3, 5.3),
        ],
    );
}

#[test]
fn a_kern_pair_of_the_face_is_applied() {
    let document = edited_in(HELLO, latin_face(), Some("Kerned"), "AV").unwrap();
    assert_placed(&document, &[("A", 100.0, 6.0), ("V", 105.0, 6.0)]);
}

#[test]
fn a_ligature_of_the_face_is_one_glyph_that_reads_as_its_letters() {
    let document = edited_in(HELLO, latin_face(), Some("Kerned"), "fiA").unwrap();
    assert_placed(&document, &[("fi", 100.0, 8.0), ("A", 108.0, 6.0)]);
    assert_eq!(glyphs_shown(&document), 2);
}

#[test]
fn letter_spacing_parts_a_ligature() {
    // `Tc` of 1 point: no optional ligature (CSS Text 3, 8.2.1), and each
    // character is a point further on.
    let content = "BT /F1 10 Tf 1 Tc 100 700 Td (Hello) Tj ET";
    let document = edited_in(content, latin_face(), Some("Kerned"), "fi").unwrap();
    assert_placed(&document, &[("f", 100.0, 6.0), ("i", 107.0, 6.0)]);
}

#[test]
fn letter_spacing_does_not_part_joined_letters() {
    let content = "BT /F1 10 Tf 1 Tc 100 700 Td (Hello) Tj ET";
    let document = edited_from(content, arabic_face(), &format!("{BEH}{BEH}")).unwrap();
    let found = placed(&document);
    // The block is wider by the spacing between its five glyphs: it ends at
    // 134.
    assert!((found[0].1 - (134.0 - 5.1)).abs() < NEAR, "{found:?}");
    assert!((found[1].1 - (134.0 - 5.1 - 5.3)).abs() < NEAR, "{found:?}");
}

#[test]
fn a_vowel_sign_written_before_its_consonant_reads_after_it() {
    let text = format!("{KA}{I_MATRA}");
    let document = edited(indic_face(), &text);
    let read: String = characters(&document).into_iter().map(|c| c.text).collect();
    assert_eq!(read, text);
    // The sign's glyph comes first on the page, the consonant after it.
    assert_placed(&document, &[(&text, 100.0, 2.5)]);
    assert_eq!(glyphs_shown(&document), 2);
}

#[test]
fn a_mark_above_the_line_is_read_with_its_base() {
    let text = format!("e{ACUTE}e");
    let document = edited(marked_face(), &text);
    let read: String = characters(&document).into_iter().map(|c| c.text).collect();
    assert_eq!(read, text);
}

#[test]
fn a_block_with_marks_is_taken_out_whole() {
    // Two marks on one base stand at one place; neither is a glyph drawn
    // twice, and both go with the block.
    let document = edited(marked_face(), &format!("e{ACUTE}{ACUTE}"));
    assert_eq!(glyphs_shown(&document), 3);
    let block = document.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    let without = delete_text_block(&document, 1, &block, &NoProgress).unwrap();
    assert_eq!(glyphs_shown(&without), 0);
}

#[test]
fn a_shaped_block_is_edited_again_from_its_own_baseline() {
    let first = edited(marked_face(), &format!("e{ACUTE}"));
    let dir = tempfile::tempdir().unwrap();
    let list = list_of(&dir, marked_face());
    let block = first.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    let baseline = block.lines[0].chars[0].rect.bottom;
    let second = edit_text(
        &first,
        1,
        &block,
        &TextEdit::new("e").with_fonts(&list),
        &NoProgress,
    )
    .unwrap()
    .document;
    assert_eq!(glyphs_shown(&second), 1);
    let chars = characters(&second);
    assert!((chars[0].rect.bottom - baseline).abs() * PAGE_WIDTH < NEAR);
}

#[test]
fn text_that_needs_shaping_is_not_set_in_the_page_font() {
    // The page font has a code for the acute, one glyph for each character:
    // it cannot put the mark on its base.
    let font = b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /FirstChar 101 /LastChar 128 \
        /Widths [600 600 600 600 600 600 600 600 600 600 600 600 600 600 600 600 600 600 600 600 \
        600 600 600 600 600 600 600 0] \
        /Encoding << /BaseEncoding /WinAnsiEncoding /Differences [128 /acutecomb] >> >>";
    let doc = build(
        "BT /F2 10 Tf 100 700 Td (eeee) Tj ET",
        "/F2 61 0 R",
        "",
        None,
        &[(61, font)],
    )
    .open();
    let block = doc.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    let edit = TextEdit::new(format!("e{ACUTE}"));
    assert!(matches!(
        edit_text(&doc, 1, &block, &edit, &NoProgress),
        Err(PdfError::FontListRequired)
    ));
}

#[test]
fn a_face_with_no_rules_for_a_script_that_needs_them_is_refused() {
    // The letters are in the cmap, but nothing joins them or reorders the
    // vowel sign.
    let unjoined = face("Unjoined", &[(Some(BEH), 500)], None, None);
    assert!(matches!(
        edited_from(HELLO, unjoined, &format!("{BEH}{BEH}")),
        Err(PdfError::NoGlyphForCharacter { character: BEH })
    ));
    let unordered = face(
        "Unordered",
        &[(Some(KA), 600), (Some(I_MATRA), 250)],
        None,
        None,
    );
    assert!(matches!(
        edited_from(HELLO, unordered, &format!("{KA}{I_MATRA}")),
        Err(PdfError::NoGlyphForCharacter { character: KA })
    ));
}

/// The lines of the page's one block, each as its characters and the left
/// edge of each in points.
fn lines(document: &Document) -> Vec<Vec<(String, f64)>> {
    document
        .text_page(1, &NoProgress)
        .unwrap()
        .blocks
        .iter()
        .flat_map(|block| &block.lines)
        .map(|line| {
            line.chars
                .iter()
                .map(|ch| (ch.text.clone(), ch.rect.left * PAGE_WIDTH))
                .collect()
        })
        .collect()
}

#[test]
fn lines_are_broken_by_their_shaped_width() {
    // The block is 30 points wide. Four BEH are 5.1 + 5.2 + 5.2 + 5.3 =
    // 20.8; a space (2.5) and four more do not fit.
    let font = face(
        "Joining",
        &[
            (Some(BEH), 500),
            (None, 510),
            (None, 520),
            (None, 530),
            (Some(' '), 250),
        ],
        Some(Layout {
            scripts: vec![*b"arab"],
            features: vec![
                (*b"init", single(&[(1, 2)])),
                (*b"medi", single(&[(1, 3)])),
                (*b"fina", single(&[(1, 4)])),
            ],
        }),
        None,
    );
    let word = BEH.to_string().repeat(4);
    let found = lines(&edited(font, &format!("{word} {word}")));
    assert_eq!(found.len(), 2, "{found:?}");
    for line in found {
        let text: String = line.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(text, word);
        // Right to left: the first letter's box ends at the block's edge.
        assert!((line[0].1 - (130.0 - 5.1)).abs() < NEAR, "{line:?}");
    }
}

#[test]
fn an_empty_line_and_a_line_of_no_script_are_set() {
    let digits = face("Digits", &[(Some('1'), 400), (Some('!'), 300)], None, None);
    let document = edited(digits, "1!\n\n1");
    let read: Vec<String> = lines(&document)
        .into_iter()
        .map(|line| line.into_iter().map(|(text, _)| text).collect())
        .collect();
    assert_eq!(read, ["1!", "1"]);
}

#[test]
fn added_text_is_shaped() {
    let dir = tempfile::tempdir().unwrap();
    let list = list_of(&dir, arabic_face());
    let doc = one_page(HELLO).open();
    let text = doc.text_page(1, &NoProgress).unwrap();
    let new = NewText::new(format!("{BEH}{BEH}"), (0.5, 0.5), 0.2).with_fonts(&list);
    let added = add_text(&doc, 1, Follow::Nearest(&text), &new, &NoProgress).unwrap();
    // The box starts at x = 306 and is 122.4 wide: the initial form (510) is
    // rightmost.
    let page = added.document.text_page(1, &NoProgress).unwrap();
    let first = &page.blocks[1].lines[0].chars[0];
    assert!((first.rect.right * PAGE_WIDTH - 428.4).abs() < NEAR);
    assert!(((first.rect.right - first.rect.left) * PAGE_WIDTH - 5.1).abs() < NEAR);
}

#[test]
fn a_variable_face_is_placed_by_the_widths_of_its_instance() {
    // `A` and `V` advance 600 by default and 700 at weight 700, the instance
    // a bold block takes. The `W` array and the shaper must agree on it, or
    // every glyph after the first is out of place.
    let square = vec![vec![
        (0, 0, true),
        (100, 0, true),
        (100, 100, true),
        (0, 100, true),
    ]];
    let mut spec = SfntSpec::new(vec![
        Glyph {
            name: ".notdef",
            advance: 500,
            contours: vec![],
        },
        Glyph {
            name: "A",
            advance: 600,
            contours: square.clone(),
        },
        Glyph {
            name: "V",
            advance: 600,
            contours: square,
        },
    ]);
    spec.unicode = vec![(u16::from(b'A'), 1), (u16::from(b'V'), 2)];
    spec.family = "Varying";
    spec.full = "Varying";
    spec.postscript = "Varying";
    let wider = Move {
        dx: vec![0; 4],
        dy: vec![0; 4],
        advance: 100,
    };
    spec.extra_names = vec![(256, "Bold")];
    spec.variable = Some(Variable {
        tag: *b"wght",
        min: 400,
        default: 400,
        max: 700,
        moves: vec![None, Some(wider.clone()), Some(wider)],
        instances: vec![Instance {
            name_id: 256,
            value: 700,
            postscript_name_id: None,
        }],
    });
    let dir = tempfile::tempdir().unwrap();
    let list = list_of(&dir, sfnt::build(&spec));
    let bold =
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold /Encoding /WinAnsiEncoding >>";
    let doc = build(
        "BT /F2 10 Tf 100 700 Td (Hello) Tj ET",
        "/F2 61 0 R",
        "",
        None,
        &[(61, bold)],
    )
    .open();
    let block = doc.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    let edit = TextEdit::new("AVA")
        .with_fonts(&list)
        .with_style(TextStyle::default().with_family("Varying"));
    let document = edit_text(&doc, 1, &block, &edit, &NoProgress)
        .unwrap()
        .document;
    assert_placed(
        &document,
        &[("A", 100.0, 7.0), ("V", 107.0, 7.0), ("A", 114.0, 7.0)],
    );
}
