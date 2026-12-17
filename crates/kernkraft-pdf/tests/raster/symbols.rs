// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `Symbol` and `ZapfDingbats` with no program: ISO 32000-1, 9.6.2.2 and
//! Annex D (D.5 and D.6, their built-in encodings). A list's face of their
//! families draws them, else the face shipped with the crate. Another font
//! named like a symbol font takes the face with the most of its characters.
//!
//! Each face of a list is a TrueType font whose glyphs are one rectangle,
//! 500 by 700 units on an em of 1000 units, for each character it is given.
//! The PDF fonts state a width of 600, the advance of that glyph, so at size
//! 20 at (2, 2) a drawn character covers x 2 to 12 and rows 4 to 18.

use fontkit::sfnt::{self, Glyph, SfntSpec};
use kernkraft_font::FontList;
use kernkraft_pdf::render::LeftOut;
use kernkraft_pdf::syntax::Name;

use super::*;

const CHECK_MARK: char = '\u{2713}';
const ALPHA: char = '\u{03B1}';

/// The family each shipped face is reported under.
const SHIPPED_SYMBOL: &str = "Standard Symbols PS";
const SHIPPED_DINGBATS: &str = "Dingbats";

/// The characters Adobe's AFM files encode, the space aside: 188 of Symbol,
/// and 187 of ZapfDingbats once the 14 ornaments its AFM puts at codes 128
/// to 141 are left out, which Annex D.6 does not encode.
const SYMBOL_MARKS: usize = 188;
const DINGBATS_MARKS: usize = 187;

/// The side of one code's cell on the page of all codes, in points, and the
/// cells of one row and of one column.
const CELL: u32 = 24;
const CELLS: u32 = 16;

/// A face of `family` with a glyph for each of `characters`.
fn face(family: &'static str, characters: &[char]) -> Vec<u8> {
    let glyph = |name: &'static str, contours| Glyph {
        name,
        advance: 600,
        contours,
    };
    let mut glyphs = vec![glyph(".notdef", vec![])];
    for _ in characters {
        glyphs.push(glyph(
            "mark",
            vec![vec![
                (0, 0, true),
                (500, 0, true),
                (500, 700, true),
                (0, 700, true),
            ]],
        ));
    }
    let mut spec = SfntSpec::new(glyphs);
    spec.unicode = characters
        .iter()
        .zip(1u16..)
        .map(|(&c, glyph)| (u16::try_from(u32::from(c)).unwrap(), glyph))
        .collect();
    spec.unicode.sort_unstable();
    spec.family = family;
    sfnt::build(&spec)
}

/// The page that shows `code` in the font `base`, drawn with a list of
/// `faces`, and the family of the substitute when there is one.
fn drawn(base: &str, code: char, faces: &[(&'static str, &[char])]) -> (Raster, Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let list = listed(dir.path(), faces);
    shown(base, "", code, 600, Some(&list))
}

/// A list of one face for each entry of `faces`, written in `dir`.
fn listed(dir: &std::path::Path, faces: &[(&'static str, &[char])]) -> FontList {
    let paths: Vec<_> = faces
        .iter()
        .enumerate()
        .map(|(number, (family, characters))| {
            let path = dir.join(format!("{number}.ttf"));
            std::fs::write(&path, face(family, characters)).unwrap();
            path
        })
        .collect();
    FontList::index(&paths, &NoProgress).unwrap()
}

/// The page that shows `code` at size 20 in the font `base`, which states
/// `width` for it and has `entries` in its dictionary.
fn shown(
    base: &str,
    entries: &str,
    code: char,
    width: u32,
    list: Option<&FontList>,
) -> (Raster, Option<String>) {
    let number = u32::from(code);
    let font = format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /{base} /FirstChar {number} \
         /LastChar {number} /Widths [{width}] {entries} >>"
    );
    let doc = square_page(
        &format!("BT /F1 20 Tf 2 2 Td ({code}) Tj ET"),
        "/Font << /F1 20 0 R >>",
        &[(20, font.as_bytes())],
    );
    let options = RenderOptions {
        fonts: list,
        ..Default::default()
    };
    let raster = render_with(&doc, &options).unwrap();
    (raster, substitute(&doc))
}

fn substitute(doc: &Document) -> Option<String> {
    doc.diagnostics().into_iter().find_map(|d| match d.kind {
        DiagnosticKind::FontSubstituted { family, .. } => Some(family),
        _ => None,
    })
}

/// The number of codes of the font `base` that leave ink, with no font list,
/// each code in a cell of its own, and the family of the substitute.
fn codes_with_ink(base: &str) -> (usize, Option<String>) {
    let content: String = (0..=u8::MAX)
        .map(|code| {
            let (column, row) = (u32::from(code) % CELLS, u32::from(code) / CELLS);
            let (x, y) = (column * CELL + 4, (CELLS - row - 1) * CELL + 6);
            format!("BT /F1 16 Tf {x} {y} Td <{code:02X}> Tj ET\n")
        })
        .collect();
    let side = CELL * CELLS;
    let font = format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} >>");
    let doc = document(
        &format!("/MediaBox [0 0 {side} {side}]"),
        &content,
        "/Font << /F1 20 0 R >>",
        &[(20, font.as_bytes())],
    );
    let raster = render(&doc);
    let inked = (0..CELLS * CELLS)
        .filter(|cell| {
            let (left, top) = (cell % CELLS * CELL, cell / CELLS * CELL);
            (top..top + CELL).any(|y| (left..left + CELL).any(|x| px(&raster, x, y) != WHITE))
        })
        .count();
    (inked, substitute(&doc))
}

/// The column of the rightmost pixel with ink, when there is one.
fn rightmost_ink(raster: &Raster) -> Option<u32> {
    (0..raster.width)
        .rev()
        .find(|&x| (0..raster.height).any(|y| px(raster, x, y) != WHITE))
}

fn assert_drawn(raster: &Raster) {
    assert_box(raster, 2, 4, 12, 18, BLACK);
    assert!(raster.left_out.is_empty(), "{:?}", raster.left_out);
}

#[test]
fn every_character_of_symbol_is_drawn_with_no_font_list() {
    let (inked, family) = codes_with_ink("Symbol");
    assert_eq!(inked, SYMBOL_MARKS);
    assert_eq!(family.as_deref(), Some(SHIPPED_SYMBOL));
}

#[test]
fn every_character_of_zapf_dingbats_is_drawn_with_no_font_list() {
    let (inked, family) = codes_with_ink("ZapfDingbats");
    assert_eq!(inked, DINGBATS_MARKS);
    assert_eq!(family.as_deref(), Some(SHIPPED_DINGBATS));
}

// Code `3` of ZapfDingbats is glyph `a19`, the check mark (D.6), and code `a`
// of Symbol is `alpha` (D.5).
#[test]
fn the_shipped_face_is_taken_before_a_face_of_another_family() {
    for (base, code, has, shipped) in [
        ("ZapfDingbats", '3', CHECK_MARK, SHIPPED_DINGBATS),
        ("Symbol", 'a', ALPHA, SHIPPED_SYMBOL),
        ("SymbolMT", 'a', ALPHA, SHIPPED_SYMBOL),
    ] {
        let (raster, family) = drawn(base, code, &[("Other", &[has])]);
        assert_eq!(family.as_deref(), Some(shipped), "{base}");
        assert!(raster.left_out.is_empty(), "{base}: {:?}", raster.left_out);
        assert!(rightmost_ink(&raster).is_some(), "{base}");
    }
}

#[test]
fn a_family_of_the_list_is_taken_before_the_shipped_face() {
    for (base, code, family, has) in [
        ("ZapfDingbats", '3', "D050000L", CHECK_MARK),
        ("Symbol", 'a', "Standard Symbols L", ALPHA),
    ] {
        let (raster, found) = drawn(base, code, &[(family, &[has])]);
        assert_drawn(&raster);
        assert_eq!(found.as_deref(), Some(family), "{base}");
    }
}

#[test]
fn a_face_of_the_list_that_cannot_be_read_gives_way_to_the_shipped_face() {
    let dir = tempfile::tempdir().unwrap();
    let list = listed(dir.path(), &[("Dingbats", &[CHECK_MARK])]);
    std::fs::remove_file(dir.path().join("0.ttf")).unwrap();
    let (raster, family) = shown("ZapfDingbats", "", '3', 600, Some(&list));
    assert_eq!(family.as_deref(), Some(SHIPPED_DINGBATS));
    assert!(raster.left_out.is_empty(), "{:?}", raster.left_out);
}

#[test]
fn a_shipped_glyph_is_fitted_to_the_width_the_font_states() {
    let narrow = shown("ZapfDingbats", "", '3', 300, None).0;
    let wide = shown("ZapfDingbats", "", '3', 900, None).0;
    assert!(rightmost_ink(&narrow).unwrap() < rightmost_ink(&wide).unwrap());
}

#[test]
fn a_character_the_lists_face_lacks_is_a_missing_glyph() {
    // Code `4` is `a20`, the heavy check mark, which the one face lacks.
    let (raster, family) = drawn("ZapfDingbats", '4', &[("Dingbats", &[CHECK_MARK])]);
    assert_eq!(family.as_deref(), Some("Dingbats"));
    assert_eq!(
        raster.left_out,
        vec![LeftOut::GlyphMissing {
            resource: Name::new("F1"),
            base_font: Some("ZapfDingbats".to_owned()),
        }]
    );
}

/// The entries of a symbol font that is neither of the two: its codes are
/// those of WinAnsiEncoding.
const WIN_ANSI: &str = "/Encoding /WinAnsiEncoding";

#[test]
fn another_symbol_font_takes_the_face_with_the_most_of_its_characters() {
    let dir = tempfile::tempdir().unwrap();
    let list = listed(
        dir.path(),
        &[("First", &['a']), ("Second", &['a', 'b', 'c'])],
    );
    let (raster, family) = shown("WebSymbols", WIN_ANSI, 'a', 600, Some(&list));
    assert_drawn(&raster);
    assert_eq!(family.as_deref(), Some("Second"));
}

// A space has no marks, so a face that has only that of the font's
// characters cannot draw any of them.
#[test]
fn a_face_with_none_of_the_fonts_marks_is_no_substitute() {
    let dir = tempfile::tempdir().unwrap();
    let list = listed(dir.path(), &[("Roboto", &[' ', CHECK_MARK])]);
    let (raster, family) = shown("WebSymbols", WIN_ANSI, 'a', 600, Some(&list));
    assert_eq!(family, None);
    assert_eq!(
        raster.left_out,
        vec![LeftOut::FontUnavailable {
            resource: Name::new("F1"),
            base_font: Some("WebSymbols".to_owned()),
        }]
    );
}

#[test]
fn another_symbol_font_has_no_shipped_face() {
    let (raster, family) = shown("WebSymbols", WIN_ANSI, 'a', 600, None);
    assert_eq!(family, None);
    assert_eq!(raster.left_out.len(), 1);
}

#[test]
fn a_font_that_is_not_symbolic_by_name_is_not_chosen_by_coverage() {
    let (raster, family) = drawn("Helvetica", 'a', &[("Only", &['a'])]);
    assert_eq!(family, None);
    assert_eq!(raster.left_out.len(), 1);
}
