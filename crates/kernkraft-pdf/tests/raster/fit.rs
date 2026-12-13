// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A substitute face fitted to the font it stands in for: ISO 32000-1, 9.6.2.2
//! (a font that is not embedded), 9.8.1 and Table 122 (`ItalicAngle`,
//! `StemV`) and 9.2.4 (glyph widths).
//!
//! The list holds one regular, upright face on an em of 1000 units. Its `l`
//! is a stem 100 units wide and 700 high with an advance of 200, so its stem
//! is 100; its `A` is a rectangle 500 by 700 with an advance of 600. At size
//! 10 a unit is a hundredth of a point.

use fontkit::sfnt::{self, Glyph, SfntSpec};
use kernkraft_font::FontList;

use super::*;

/// The family the face is listed under: one a sans serif font is looked
/// for in.
const FAMILY: &str = "Liberation Sans";

fn face() -> Vec<u8> {
    let rectangle = |width: i16, advance: u16, name: &'static str| Glyph {
        name,
        advance,
        contours: vec![vec![
            (0, 0, true),
            (width, 0, true),
            (width, 700, true),
            (0, 700, true),
        ]],
    };
    let mut spec = SfntSpec::new(vec![
        Glyph {
            name: ".notdef",
            advance: 0,
            contours: vec![],
        },
        rectangle(500, 600, "A"),
        rectangle(100, 200, "l"),
    ]);
    spec.unicode = vec![(0x41, 1), (0x6C, 2)];
    spec.family = FAMILY;
    sfnt::build(&spec)
}

/// Renders `content` with the font at object 20 given by `font` (and its
/// descriptor at 21 when `descriptor` is given) drawn from a list of the
/// one face.
fn render_substituted(content: &str, font: &str, descriptor: Option<&str>) -> Raster {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.ttf");
    std::fs::write(&path, face()).unwrap();
    let list = FontList::index(&[path], &NoProgress).unwrap();
    let mut objects = vec![(20, font.as_bytes())];
    if let Some(descriptor) = descriptor {
        objects.push((21, descriptor.as_bytes()));
    }
    let doc = square_page(content, "/Font << /F1 20 0 R >>", &objects);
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

/// A simple font named `name` with no program, `Widths` for codes 65 to
/// 108 that give `A` and `l` the widths named, and a descriptor at 21.
fn simple_font(name: &str, a_width: u32, l_width: u32) -> String {
    let mut widths = [0; 44];
    widths[0] = a_width;
    widths[43] = l_width;
    let widths: Vec<String> = widths.iter().map(u32::to_string).collect();
    format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /{name} /FirstChar 65 /LastChar 108 \
         /Widths [{}] /Encoding /WinAnsiEncoding /FontDescriptor 21 0 R >>",
        widths.join(" ")
    )
}

/// A descriptor with no program: `Flags` 32 is a nonsymbolic font.
fn descriptor(name: &str, italic_angle: f64, stem_v: u32) -> String {
    format!(
        "<< /Type /FontDescriptor /FontName /{name} /Flags 32 /FontBBox [0 0 600 700] \
         /ItalicAngle {italic_angle} /Ascent 800 /Descent -200 /CapHeight 700 \
         /StemV {stem_v} >>"
    )
}

/// How dark the raster is: the sum of every pixel's darkness.
fn ink(raster: &Raster) -> u32 {
    (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
        .map(|(x, y)| 255 - u32::from(px(raster, x, y)[0]))
        .sum()
}

/// The x of the middle of row `y`'s ink, in pixels.
fn ink_centre(raster: &Raster, row: u32) -> f64 {
    let (mut total, mut moment) = (0.0, 0.0);
    for x in 0..SIDE {
        let dark = f64::from(255 - px(raster, x, row)[0]);
        total += dark;
        moment += dark * (f64::from(x) + 0.5);
    }
    moment / total
}

#[test]
fn a_regular_face_for_a_bold_font_is_emboldened_to_its_stem() {
    // StemV 300 against the face's 100: each side of the stem moves out
    // 100 units, one point. The `l` at (5, 5) covers x 5 to 6 and y 5 to
    // 12 (rows 8 to 15); emboldened, x 4 to 7 and y 4 to 13 (rows 7 to 16).
    let content = "BT /F1 10 Tf 5 5 Td (l) Tj ET";
    let regular = render_substituted(
        content,
        &simple_font("TestSans", 600, 200),
        Some(&descriptor("TestSans", 0.0, 300)),
    );
    assert_box(&regular, 5, 8, 6, 15, BLACK);
    assert_box(&regular, 4, 0, 5, SIDE, WHITE);
    assert_box(&regular, 6, 0, 7, SIDE, WHITE);
    let bold = render_substituted(
        content,
        &simple_font("TestSans-Bold", 600, 200),
        Some(&descriptor("TestSans-Bold", 0.0, 300)),
    );
    assert_box(&bold, 4, 7, 7, 16, BLACK);
    assert_box(&bold, 3, 0, 4, SIDE, WHITE);
    assert_box(&bold, 7, 0, 8, SIDE, WHITE);
}

#[test]
fn a_face_already_as_heavy_as_the_stem_is_not_emboldened() {
    let bold = render_substituted(
        "BT /F1 10 Tf 5 5 Td (l) Tj ET",
        &simple_font("TestSans-Bold", 600, 200),
        Some(&descriptor("TestSans-Bold", 0.0, 100)),
    );
    assert_box(&bold, 5, 8, 6, 15, BLACK);
    assert_box(&bold, 4, 0, 5, SIDE, WHITE);
    assert_box(&bold, 6, 0, 7, SIDE, WHITE);
}

#[test]
fn an_upright_face_for_an_italic_font_is_slanted_by_its_angle() {
    // ItalicAngle -45: every point moves right by its height. Row 14 holds
    // y 5 to 6 of the stem and row 8 holds y 11 to 12, so the ink of row 8
    // is 6 points right of that of row 14, and row 14's lies in x 5 to 7.
    let raster = render_substituted(
        "BT /F1 10 Tf 5 5 Td (l) Tj ET",
        &simple_font("TestSans-Italic", 600, 200),
        Some(&descriptor("TestSans-Italic", -45.0, 100)),
    );
    let lean = ink_centre(&raster, 8) - ink_centre(&raster, 14);
    assert!((lean - 6.0).abs() < 0.05, "{lean}");
    assert_box(&raster, 0, 14, 5, 15, WHITE);
    assert_box(&raster, 7, 14, SIDE, 15, WHITE);
}

#[test]
fn a_standard_bold_oblique_font_with_no_descriptor_is_heavier_and_slanted() {
    // Helvetica-BoldOblique's own metrics give its slant and stem. The
    // same text in Helvetica, drawn from the same face, is neither.
    let font = |name: &str| {
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>")
    };
    let content = "BT /F1 10 Tf 5 5 Td (l) Tj ET";
    let plain = render_substituted(content, &font("Helvetica"), None);
    let heavy = render_substituted(content, &font("Helvetica-BoldOblique"), None);
    assert!(ink(&heavy) > ink(&plain), "{} {}", ink(&heavy), ink(&plain));
    let lean = |raster: &Raster| ink_centre(raster, 8) - ink_centre(raster, 14);
    assert!(lean(&plain).abs() < 0.05, "{}", lean(&plain));
    assert!(lean(&heavy) > 1.0, "{}", lean(&heavy));
}

#[test]
fn each_glyph_is_scaled_to_the_width_the_pdf_gives() {
    // `Widths` of 1200 for an `A` whose advance is 600: the rectangle is
    // 1000 units wide, 5 points at size 5, and the pen moves 6. At (2, 2)
    // the two letters cover x 2 to 7 and 8 to 13, y 2 to 5.5 (rows 14.5 to
    // 18), with a column of white between them.
    let raster = render_substituted(
        "BT /F1 5 Tf 2 2 Td (AA) Tj ET",
        &simple_font("TestSans", 1200, 200),
        Some(&descriptor("TestSans", 0.0, 100)),
    );
    assert_box(&raster, 2, 15, 7, 18, BLACK);
    assert_box(&raster, 7, 0, 8, SIDE, WHITE);
    assert_box(&raster, 8, 15, 13, 18, BLACK);
    assert_box(&raster, 13, 0, SIDE, SIDE, WHITE);
}

#[test]
fn a_font_without_widths_is_drawn_at_the_faces_own_widths() {
    // No `Widths` and no standard metrics: the `A` keeps its 500 units,
    // 2.5 points at size 5, from x 2 to 4.5.
    let font = "<< /Type /Font /Subtype /TrueType /BaseFont /TestSans \
                /Encoding /WinAnsiEncoding /FontDescriptor 21 0 R >>";
    let raster = render_substituted(
        "BT /F1 5 Tf 2 2 Td (A) Tj ET",
        font,
        Some(&descriptor("TestSans", 0.0, 100)),
    );
    assert_box(&raster, 2, 15, 4, 18, BLACK);
    assert_box(&raster, 5, 0, SIDE, SIDE, WHITE);
}
