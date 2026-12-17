// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A Type 1 face as the substitute of a font that is not embedded (ISO
//! 32000-1, 9.6.2.2). Such a face has no `cmap`: a glyph is found by the
//! character its name stands for (Adobe Glyph List Specification), and
//! failing that by the name the PDF's encoding gives the code.
//!
//! The faces are on an em of 1000 units, every advance 600 unless said. A
//! `BIG` glyph is 500 by 700 units: at size 20 at (2, 2) it covers x 2 to 12
//! and rows 4 to 18. A `SMALL` one is 200 by 200: x 2 to 6, rows 14 to 18.

use fontkit::{Cs, Type1Spec};
use kernkraft_font::FontList;
use kernkraft_pdf::render::LeftOut;
use kernkraft_pdf::syntax::Name;

use super::*;

const BIG: (i32, i32) = (500, 700);
const SMALL: (i32, i32) = (200, 200);
const SHOW_A: &str = "BT /F1 20 Tf 2 2 Td (A) Tj ET";

/// A charstring for a rectangle at the origin with the advance given.
fn rectangle((width, height): (i32, i32), advance: i32) -> Cs {
    Cs::new()
        .with(&[0, advance], "hsbw")
        .with(&[0, 0], "rmoveto")
        .with(&[width], "hlineto")
        .with(&[height], "vlineto")
        .with(&[-width], "hlineto")
        .op("closepath")
        .op("endchar")
}

/// A Type 1 face of `family` with `.notdef` and then `glyphs`. `.notdef`
/// has marks, so drawing it would show.
fn face(family: &str, glyphs: &[(&str, (i32, i32), i32)]) -> Vec<u8> {
    let mut all = vec![(".notdef", rectangle(BIG, 600))];
    all.extend(
        glyphs
            .iter()
            .map(|&(name, size, advance)| (name, rectangle(size, advance))),
    );
    let mut spec = Type1Spec::new(all);
    spec.family = family.to_owned();
    spec.pfb()
}

/// `content` drawn with a list of the one face, the font at object 20 and
/// `extra` further objects.
fn drawn(content: &str, face: &[u8], extra: &[(u32, &[u8])]) -> Raster {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.pfb");
    std::fs::write(&path, face).unwrap();
    let list = FontList::index(&[path], &NoProgress).unwrap();
    let doc = square_page(content, "/Font << /F1 20 0 R >>", extra);
    let options = RenderOptions {
        fonts: Some(&list),
        ..Default::default()
    };
    let raster = render_with(&doc, &options).unwrap();
    assert_eq!(
        diagnostics_of(&doc, |k| matches!(
            k,
            DiagnosticKind::FontSubstituted { .. }
        ))
        .len(),
        1,
        "{:?}",
        doc.diagnostics()
    );
    raster
}

/// A simple font with no program that gives code `code` a width of 600;
/// `entries` are its `Encoding` and anything else.
fn font(base: &str, code: u8, entries: &str) -> String {
    format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /{base} /FirstChar {code} \
         /LastChar {code} /Widths [600] {entries} >>"
    )
}

/// The `ToUnicode` CMap that gives the code written `code` the character
/// written `unicode`, both in hexadecimal (9.10.3).
fn to_unicode(code: &str, unicode: &str) -> Vec<u8> {
    let low = "0".repeat(code.len());
    let high = "F".repeat(code.len());
    let cmap = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         1 begincodespacerange <{low}> <{high}> endcodespacerange \
         1 beginbfchar <{code}> <{unicode}> endbfchar endcmap end end"
    );
    stream("", cmap.as_bytes())
}

fn assert_shape(raster: &Raster, (width, height): (u32, u32)) {
    assert_box(raster, 2, 18 - height, 2 + width, 18, BLACK);
    assert_box(raster, 2 + width, 0, SIDE, SIDE, WHITE);
    assert_box(raster, 0, 0, SIDE, 18 - height, WHITE);
    assert!(raster.left_out.is_empty(), "{:?}", raster.left_out);
}

fn assert_big(raster: &Raster) {
    assert_shape(raster, (10, 14));
}

#[test]
fn a_glyph_is_found_by_the_character_its_name_stands_for() {
    // The encoding names the code `A`; the face calls that character
    // `uni0041`.
    let font = font("TestSans", 65, "/Encoding /WinAnsiEncoding");
    let raster = drawn(
        SHOW_A,
        &face("Helvetica", &[("uni0041", BIG, 600)]),
        &[(20, font.as_bytes())],
    );
    assert_big(&raster);
}

#[test]
fn the_name_with_no_suffix_is_taken_for_a_character() {
    let font = font("TestSans", 65, "/Encoding /WinAnsiEncoding");
    let raster = drawn(
        SHOW_A,
        &face("Helvetica", &[("A.alt", SMALL, 600), ("A", BIG, 600)]),
        &[(20, font.as_bytes())],
    );
    assert_big(&raster);
}

#[test]
fn a_name_with_a_suffix_is_taken_when_it_is_the_only_one() {
    let font = font("TestSans", 65, "/Encoding /WinAnsiEncoding");
    let raster = drawn(
        SHOW_A,
        &face("Helvetica", &[("A.alt", BIG, 600)]),
        &[(20, font.as_bytes())],
    );
    assert_big(&raster);
}

#[test]
fn the_character_is_taken_before_the_name() {
    // `ToUnicode` says the code is `B`, the encoding names it `A`.
    let font = font(
        "TestSans",
        65,
        "/Encoding /WinAnsiEncoding /ToUnicode 23 0 R",
    );
    let cmap = to_unicode("41", "0042");
    let raster = drawn(
        SHOW_A,
        &face("Helvetica", &[("A", SMALL, 600), ("B", BIG, 600)]),
        &[(20, font.as_bytes()), (23, &cmap)],
    );
    assert_big(&raster);
}

#[test]
fn the_name_is_taken_when_no_glyph_has_the_character() {
    // `ToUnicode` says `B`, which the face lacks; it has the `A` named.
    let font = font(
        "TestSans",
        65,
        "/Encoding /WinAnsiEncoding /ToUnicode 23 0 R",
    );
    let cmap = to_unicode("41", "0042");
    let raster = drawn(
        SHOW_A,
        &face("Helvetica", &[("A", BIG, 600)]),
        &[(20, font.as_bytes()), (23, &cmap)],
    );
    assert_big(&raster);
}

#[test]
fn a_name_that_stands_for_no_character_is_found_by_name() {
    let font = font(
        "TestSans",
        65,
        "/Encoding << /Type /Encoding /Differences [65 /mystery] >>",
    );
    let raster = drawn(
        SHOW_A,
        &face("Helvetica", &[("mystery", BIG, 600)]),
        &[(20, font.as_bytes())],
    );
    assert_big(&raster);
}

#[test]
fn a_code_named_notdef_is_a_missing_glyph() {
    let font = font(
        "TestSans",
        65,
        "/Encoding << /Type /Encoding /Differences [65 /.notdef] >>",
    );
    let raster = drawn(
        SHOW_A,
        &face("Helvetica", &[("A", BIG, 600)]),
        &[(20, font.as_bytes())],
    );
    assert_box(&raster, 0, 0, SIDE, SIDE, WHITE);
    assert_eq!(
        raster.left_out,
        vec![LeftOut::GlyphMissing {
            resource: Name::new("F1"),
            base_font: Some("TestSans".to_owned()),
        }]
    );
}

// Glyph `a19` of a ZapfDingbats face is the check mark (D.6). The encoding
// names the code `uni2713`, so only the character leads to it.
#[test]
fn a_dingbats_faces_numbered_names_are_read_as_their_characters() {
    let font = font(
        "ZapfDingbats",
        51,
        "/Encoding << /Type /Encoding /Differences [51 /uni2713] >>",
    );
    let raster = drawn(
        "BT /F1 20 Tf 2 2 Td (3) Tj ET",
        &face("Dingbats", &[("a19", BIG, 600)]),
        &[(20, font.as_bytes())],
    );
    assert_big(&raster);
}

#[test]
fn a_composite_font_with_no_program_is_drawn_by_character() {
    let parent: &[u8] = b"<< /Type /Font /Subtype /Type0 /BaseFont /TestSans \
        /Encoding /Identity-H /DescendantFonts [21 0 R] /ToUnicode 23 0 R >>";
    let descendant: &[u8] = b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /TestSans \
        /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /DW 600 >>";
    let cmap = to_unicode("0001", "0041");
    let raster = drawn(
        "BT /F1 20 Tf 2 2 Td <0001> Tj ET",
        &face("Helvetica", &[("A", BIG, 600)]),
        &[(20, parent), (21, descendant), (23, &cmap)],
    );
    assert_big(&raster);
}

#[test]
fn a_regular_face_for_a_bold_font_is_emboldened_to_its_stem() {
    // StemV 300 against the stem of the face's `l`, 100: each side moves
    // out 100 units, one point at size 10. From x 5 to 6, y 5 to 12, the
    // `l` comes to x 4 to 7, y 4 to 13 (rows 7 to 16).
    let font = "<< /Type /Font /Subtype /TrueType /BaseFont /TestSans-Bold \
                /FirstChar 108 /LastChar 108 /Widths [200] /Encoding /WinAnsiEncoding \
                /FontDescriptor 21 0 R >>";
    let descriptor = "<< /Type /FontDescriptor /FontName /TestSans-Bold /Flags 32 \
                      /FontBBox [0 0 600 700] /ItalicAngle 0 /Ascent 800 /Descent -200 \
                      /CapHeight 700 /StemV 300 >>";
    let raster = drawn(
        "BT /F1 10 Tf 5 5 Td (l) Tj ET",
        &face("Helvetica", &[("l", (100, 700), 200)]),
        &[(20, font.as_bytes()), (21, descriptor.as_bytes())],
    );
    assert_box(&raster, 4, 7, 7, 16, BLACK);
    assert_box(&raster, 3, 0, 4, SIDE, WHITE);
    assert_box(&raster, 7, 0, 8, SIDE, WHITE);
}
