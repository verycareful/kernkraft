// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Which face of the application's list new text is set in, and which
//! character a refusal names (`src/edit_text/face.rs`).
//!
//! The block is set in Courier, which has none of the Cyrillic letters or
//! the private use character used here, so each edit needs a face of the
//! list. Courier asks for the monospaced families. Every face is synthetic
//! and maps exactly the characters its test names; the files are given to
//! the list in the order of their names.

use super::*;
use fontkit::sfnt::{self, Glyph, SfntSpec};
use kernkraft_font::FontList;
use kernkraft_pdf::{edit_text, PdfError, TextEdit};

/// A face of `family` with a square glyph for each of `chars`.
fn face(family: &'static str, chars: &str) -> Vec<u8> {
    let square = vec![vec![
        (0, 0, true),
        (500, 0, true),
        (500, 500, true),
        (0, 500, true),
    ]];
    let mut glyphs = vec![Glyph {
        name: ".notdef",
        advance: 500,
        contours: vec![],
    }];
    let mut unicode = Vec::new();
    for c in chars.chars() {
        unicode.push((
            u16::try_from(u32::from(c)).unwrap(),
            u16::try_from(glyphs.len()).unwrap(),
        ));
        glyphs.push(Glyph {
            name: "glyph",
            advance: 600,
            contours: square.clone(),
        });
    }
    // A `cmap` lists its characters in order.
    unicode.sort_unstable();
    let mut spec = SfntSpec::new(glyphs);
    spec.unicode = unicode;
    spec.family = family;
    spec.full = family;
    spec.postscript = family;
    sfnt::build(&spec)
}

/// The list of `faces`, each `(file name, family, characters)`.
fn list_of(dir: &tempfile::TempDir, faces: &[(&str, &'static str, &str)]) -> FontList {
    let paths: Vec<_> = faces
        .iter()
        .map(|(file, family, chars)| {
            let path = dir.path().join(file);
            std::fs::write(&path, face(family, chars)).unwrap();
            path
        })
        .collect();
    FontList::index(&paths, &NoProgress).unwrap()
}

/// The family `text` is set in when it replaces the Courier block, or the
/// character the refusal names.
fn set_in(faces: &[(&str, &'static str, &str)], text: &str) -> Result<String, char> {
    let dir = tempfile::tempdir().unwrap();
    let list = list_of(&dir, faces);
    let fixture = one_page("BT /F1 10 Tf 100 700 Td (Hello) Tj ET");
    let doc = fixture.open();
    let block = doc.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    match edit_text(
        &doc,
        1,
        &block,
        &TextEdit::new(text).with_fonts(&list),
        &NoProgress,
    ) {
        Ok(edited) => Ok(edited.substitutions[0].family.clone()),
        Err(PdfError::NoGlyphForCharacter { character }) => Err(character),
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn a_face_of_the_blocks_kind_comes_before_one_of_another_text_family() {
    let faces = [
        ("a-sans.ttf", "Noto Sans", "\u{416}"),
        ("b-mono.ttf", "Noto Sans Mono", "\u{416}"),
    ];
    assert_eq!(set_in(&faces, "\u{416}"), Ok("Noto Sans Mono".to_owned()));
}

#[test]
fn a_face_of_another_text_family_comes_before_one_that_sorts_first() {
    let faces = [
        ("a-decor.ttf", "Decor", "\u{416}"),
        ("b-serif.ttf", "Noto Serif", "\u{416}"),
    ];
    assert_eq!(set_in(&faces, "\u{416}"), Ok("Noto Serif".to_owned()));
}

#[test]
fn the_face_that_has_every_character_is_found_though_another_sorts_first() {
    let faces = [
        ("a-one.ttf", "One", "\u{416}"),
        ("b-both.ttf", "Both", "\u{414}\u{416}"),
    ];
    assert_eq!(set_in(&faces, "\u{416}\u{414}"), Ok("Both".to_owned()));
}

#[test]
fn the_refusal_names_the_character_the_preferred_face_lacks() {
    // Each character is in some face, no face has both.
    let faces = [
        ("a-serif.ttf", "Noto Serif", "\u{416}"),
        ("b-private.ttf", "Private", "\u{E000}"),
    ];
    assert_eq!(set_in(&faces, "\u{416}\u{E000}"), Err('\u{E000}'));
}

#[test]
fn the_refusal_names_a_character_no_face_has_before_any_other() {
    // The preferred face lacks U+0414, which another face has; U+0417 is in
    // none.
    let faces = [
        ("a-serif.ttf", "Noto Serif", "\u{416}"),
        ("b-other.ttf", "Other", "\u{414}"),
    ];
    assert_eq!(set_in(&faces, "\u{416}\u{414}\u{417}"), Err('\u{417}'));
}

#[test]
fn with_no_text_family_the_face_with_most_of_the_text_is_the_preferred_one() {
    let faces = [
        ("a-two.ttf", "Two", "\u{414}\u{416}"),
        ("b-one.ttf", "One", "\u{417}"),
    ];
    assert_eq!(set_in(&faces, "\u{416}\u{414}\u{417}"), Err('\u{417}'));
}
