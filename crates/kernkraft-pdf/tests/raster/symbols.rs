// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `Symbol` and `ZapfDingbats` with no program: ISO 32000-1, 9.6.2.2 and
//! Annex D (D.5 and D.6, their built-in encodings).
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
const HEAVY_CHECK_MARK: char = '\u{2714}';
const UPPER_BLADE_SCISSORS: char = '\u{2701}';
const ALPHA: char = '\u{03B1}';
const BETA: char = '\u{03B2}';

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
    let paths: Vec<_> = faces
        .iter()
        .enumerate()
        .map(|(number, (family, characters))| {
            let path = dir.path().join(format!("{number}.ttf"));
            std::fs::write(&path, face(family, characters)).unwrap();
            path
        })
        .collect();
    let list = FontList::index(&paths, &NoProgress).unwrap();
    let number = u32::from(code);
    let font = format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /{base} /FirstChar {number} \
         /LastChar {number} /Widths [600] >>"
    );
    let doc = square_page(
        &format!("BT /F1 20 Tf 2 2 Td ({code}) Tj ET"),
        "/Font << /F1 20 0 R >>",
        &[(20, font.as_bytes())],
    );
    let options = RenderOptions {
        fonts: Some(&list),
        ..Default::default()
    };
    let raster = render_with(&doc, &options).unwrap();
    let family = doc.diagnostics().into_iter().find_map(|d| match d.kind {
        DiagnosticKind::FontSubstituted { family, .. } => Some(family),
        _ => None,
    });
    (raster, family)
}

fn assert_drawn(raster: &Raster) {
    assert_box(raster, 2, 4, 12, 18, BLACK);
    assert!(raster.left_out.is_empty(), "{:?}", raster.left_out);
}

// Code `3` of ZapfDingbats is glyph `a19`, the check mark (D.6).
#[test]
fn zapf_dingbats_with_no_family_match_is_drawn_from_a_face_that_has_its_characters() {
    let (raster, family) = drawn(
        "ZapfDingbats",
        '3',
        &[("Roboto", &['A']), ("Noto Sans Symbols 2", &[CHECK_MARK])],
    );
    assert_drawn(&raster);
    assert_eq!(family.as_deref(), Some("Noto Sans Symbols 2"));
}

// Code `a` of Symbol is `alpha` (D.5).
#[test]
fn symbol_with_no_family_match_is_drawn_from_a_face_that_has_its_characters() {
    let (raster, family) = drawn(
        "Symbol",
        'a',
        &[
            ("Noto Sans Symbols 2", &[CHECK_MARK]),
            ("Roboto", &[ALPHA, BETA]),
        ],
    );
    assert_drawn(&raster);
    assert_eq!(family.as_deref(), Some("Roboto"));
}

#[test]
fn the_face_with_the_most_of_the_fonts_characters_is_taken() {
    let (raster, family) = drawn(
        "ZapfDingbats",
        '3',
        &[
            ("First", &[CHECK_MARK]),
            (
                "Second",
                &[UPPER_BLADE_SCISSORS, CHECK_MARK, HEAVY_CHECK_MARK],
            ),
        ],
    );
    assert_drawn(&raster);
    assert_eq!(family.as_deref(), Some("Second"));
}

#[test]
fn a_family_of_the_list_is_taken_before_a_face_with_more_characters() {
    for (base, code, family, has) in [
        ("ZapfDingbats", '3', "D050000L", CHECK_MARK),
        ("Symbol", 'a', "Standard Symbols PS", ALPHA),
    ] {
        let (raster, found) = drawn(
            base,
            code,
            &[
                (
                    "Other",
                    &[
                        ALPHA,
                        BETA,
                        UPPER_BLADE_SCISSORS,
                        CHECK_MARK,
                        HEAVY_CHECK_MARK,
                    ],
                ),
                (family, &[has]),
            ],
        );
        assert_drawn(&raster);
        assert_eq!(found.as_deref(), Some(family), "{base}");
    }
}

// A space has no marks, so a face that has only that of the font's
// characters cannot draw any of them.
#[test]
fn a_face_with_none_of_the_fonts_marks_is_no_substitute() {
    let (raster, family) = drawn("ZapfDingbats", '3', &[("Roboto", &[' ', 'A'])]);
    assert_eq!(family, None);
    assert_eq!(
        raster.left_out,
        vec![LeftOut::FontUnavailable {
            resource: Name::new("F1"),
            base_font: Some("ZapfDingbats".to_owned()),
        }]
    );
}

#[test]
fn a_character_the_chosen_face_lacks_is_a_missing_glyph() {
    // Code `4` is `a20`, the heavy check mark, which the one face lacks.
    let (raster, family) = drawn("ZapfDingbats", '4', &[("Only", &[CHECK_MARK])]);
    assert_eq!(family.as_deref(), Some("Only"));
    assert_eq!(
        raster.left_out,
        vec![LeftOut::GlyphMissing {
            resource: Name::new("F1"),
            base_font: Some("ZapfDingbats".to_owned()),
        }]
    );
}

#[test]
fn a_font_that_is_not_symbolic_by_name_is_not_chosen_by_coverage() {
    let (raster, family) = drawn("Helvetica", 'a', &[("Only", &['a'])]);
    assert_eq!(family, None);
    assert_eq!(raster.left_out.len(), 1);
}
