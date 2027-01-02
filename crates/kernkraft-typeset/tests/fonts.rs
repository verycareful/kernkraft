// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Choosing faces: the order of a family's sources, stand-ins, characters no
//! font has and embedded fonts that may not be used.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
use std::sync::Arc;

use kernkraft_font::FontList;
use kernkraft_fs::NoProgress;
use kernkraft_pdf::doc::{Document, OpenOptions};
use kernkraft_pdf::file::ReadLimits;
use kernkraft_pdf::syntax::Value;
use kernkraft_typeset::fonts::{Choice, EmbeddedFont, FontRequest, FontSet, FontSource, Reason};
use kernkraft_typeset::shape::Features;

const CALADEA: &[u8] = include_bytes!("../fonts/Caladea-Regular.ttf");
const MONO: &[u8] = include_bytes!("../fonts/LiberationMono-Regular.ttf");

/// A list of the fonts `files` written into `dir`.
fn installed(dir: &Path, files: &[&[u8]]) -> Arc<FontList> {
    let paths: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, data)| {
            let path = dir.join(format!("{i}.ttf"));
            std::fs::write(&path, data).unwrap();
            path
        })
        .collect();
    Arc::new(FontList::index(&paths, &NoProgress).unwrap())
}

fn embedded(family: &str, data: &[u8]) -> EmbeddedFont {
    EmbeddedFont {
        family: family.to_owned(),
        bold: false,
        italic: false,
        data: data.to_vec(),
    }
}

fn request<'a>(family: &'a str, text: &'a str) -> FontRequest<'a> {
    FontRequest {
        family,
        bold: false,
        italic: false,
        text,
        language: None,
    }
}

fn families(set: &FontSet, choices: &[Choice]) -> Vec<String> {
    choices
        .iter()
        .map(|(_, id, _)| set.face(*id).unwrap().family().to_owned())
        .collect()
}

/// Caladea with its family renamed to `Cambria`, a name of the same length.
fn as_cambria() -> Vec<u8> {
    let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_be_bytes).collect() };
    let (from, to) = (utf16("Caladea"), utf16("Cambria"));
    let mut data = CALADEA.to_vec();
    let mut at = 0;
    while at + from.len() <= data.len() {
        if data[at..at + from.len()] == from[..] {
            data[at..at + from.len()].copy_from_slice(&to);
        }
        at += 1;
    }
    data
}

#[test]
fn order_is_embedded_installed_same_widths_closest() {
    let dir = tempfile::tempdir().unwrap();
    let list = installed(dir.path(), &[&as_cambria()]);
    let set = FontSet::new(vec![embedded("Cambria", MONO)], list.clone());
    let choices = set.choose(&request("Cambria", "Aa")).unwrap();
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].2, FontSource::Embedded);
    assert_eq!(families(&set, &choices), ["Liberation Mono"]);

    let set = FontSet::new(Vec::new(), list);
    let choices = set.choose(&request("Cambria", "Aa")).unwrap();
    assert_eq!(choices[0].2, FontSource::Installed);
    assert_eq!(families(&set, &choices), ["Cambria"]);
    assert!(set.replaced().is_empty());

    let set = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let choices = set.choose(&request("Cambria", "Aa")).unwrap();
    assert_eq!(
        choices[0].2,
        FontSource::SameWidths {
            instead_of: "Cambria".to_owned()
        }
    );
    assert_eq!(families(&set, &choices), ["Caladea"]);
    let replaced = set.replaced();
    assert_eq!(
        (replaced[0].family.as_str(), replaced[0].by.as_str()),
        ("Cambria", "Caladea")
    );
    assert_eq!(replaced[0].reason, Reason::NotFound);

    let choices = set.choose(&request("Aptos", "Aa")).unwrap();
    assert_eq!(
        choices[0].2,
        FontSource::Closest {
            instead_of: "Aptos".to_owned()
        }
    );
    assert_eq!(families(&set, &choices), ["Liberation Sans"]);

    // A lighter cut of a paired family stands in from its pair.
    let choices = set.choose(&request("Calibri Light", "Aa")).unwrap();
    assert_eq!(families(&set, &choices), ["Carlito"]);
    assert!(matches!(choices[0].2, FontSource::Closest { .. }));
}

#[test]
fn text_in_two_scripts_gets_two_faces() {
    let set = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    // Caladea, the stand-in for Cambria, has no Greek.
    let text = "ab \u{3b1}\u{3b2}";
    let choices = set.choose(&request("Cambria", text)).unwrap();
    assert_eq!(families(&set, &choices), ["Caladea", "Liberation Sans"]);
    assert_eq!(choices[0].0, 0..3);
    assert_eq!(choices[1].0, 3..text.len());
    assert_eq!(set.replaced()[1].reason, Reason::LacksCharacters);

    // A mark stays with its letter, in the letter's face.
    let text = "a\u{3b1}\u{301}b";
    let choices = set.choose(&request("Cambria", text)).unwrap();
    assert_eq!(
        choices.iter().map(|c| c.0.clone()).collect::<Vec<_>>(),
        [0..1, 1..5, 5..6]
    );
    assert!(set.missing().is_empty());
}

#[test]
fn a_missing_glyph_is_reported_not_boxed_silently() {
    let set = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let text = "a\u{915}b";
    let choices = set.choose(&request("Arial", text)).unwrap();
    assert_eq!(set.missing(), ['\u{915}']);
    // The family's face draws its missing glyph; the run is not split.
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].0, 0..text.len());
}

#[test]
fn restricted_font_is_not_used() {
    let tables = common::tables(MONO);
    let os2 = &tables[b"OS/2"];
    let at = MONO
        .windows(os2.len())
        .position(|w| w == os2.as_slice())
        .unwrap()
        + 8;
    let with = |fs_type: u16| {
        let mut data = MONO.to_vec();
        data[at..at + 2].copy_from_slice(&fs_type.to_be_bytes());
        data
    };
    let none = Arc::new(FontList::default());
    // Restricted, preview and print only, and bitmaps only.
    for fs_type in [0x0002, 0x0004, 0x0200] {
        let set = FontSet::new(vec![embedded("Own", &with(fs_type))], none.clone());
        let choices = set.choose(&request("Own", "a")).unwrap();
        assert!(
            matches!(choices[0].2, FontSource::Closest { .. }),
            "{fs_type:#x}"
        );
        assert_eq!(set.replaced()[0].reason, Reason::Restricted);
    }
    // Installable and editable; with several bits the least restrictive.
    for fs_type in [0x0000, 0x0008, 0x000C] {
        let set = FontSet::new(vec![embedded("Own", &with(fs_type))], none.clone());
        let choices = set.choose(&request("Own", "a")).unwrap();
        assert_eq!(choices[0].2, FontSource::Embedded, "{fs_type:#x}");
    }
    let set = FontSet::new(vec![embedded("Own", b"not a font")], none);
    let choices = set.choose(&request("Own", "a")).unwrap();
    assert!(matches!(choices[0].2, FontSource::Closest { .. }));
    assert_eq!(set.replaced()[0].reason, Reason::Unreadable);
}

/// The widths PowerPoint's PDF states for the letters of its Calibri.
/// PowerPoint's own PDF of the deck of reference fonts.
fn fonts_pdf() -> Option<Document> {
    let Some(dir) = std::env::var_os("KERN_REFERENCE_DIR") else {
        eprintln!("skipped: KERN_REFERENCE_DIR is not set");
        return None;
    };
    let path = Path::new(&dir).join("made/fonts/fonts.pdf");
    let options = OpenOptions {
        limits: ReadLimits {
            max_object_elements: 1 << 16,
            max_xref_entries: 1 << 16,
            max_object_stream_bytes: 1 << 20,
        },
        cached_objects: 64,
        cached_object_streams: 4,
        max_diagnostics: 100,
        memory_open_limit: 0,
    };
    Some(Document::open(&path, &options, "").unwrap())
}

/// Compares the widths PowerPoint's PDF states for the letters of its font
/// `base_font` with those of the stand-in `family` is set in.
fn advances_equal(pdf: &Document, family: &str, base_font: &str) {
    let set = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let choices = set.choose(&request(family, "a")).unwrap();
    let face = set.face(choices[0].1).unwrap();

    let mut compared = std::collections::BTreeSet::new();
    for number in 1..=pdf.page_count().unwrap() {
        let page = pdf.page(number).unwrap();
        let resources = pdf.resolve(page.resources.as_ref().unwrap()).unwrap();
        let fonts = pdf.get(resources.dictionary().unwrap(), b"Font").unwrap();
        let Some(fonts) = fonts.dictionary() else {
            continue;
        };
        for (_, font) in fonts.iter() {
            let font = pdf.resolve(font).unwrap();
            let font = font.dictionary().unwrap();
            let name = |key: &[u8]| match pdf.get(font, key).unwrap().value() {
                Value::Name(name) => String::from_utf8_lossy(name.as_bytes()).into_owned(),
                _ => String::new(),
            };
            if !name(b"BaseFont").ends_with(&format!("+{base_font}"))
                || name(b"Encoding") != "WinAnsiEncoding"
            {
                continue;
            }
            let first = match pdf.get(font, b"FirstChar").unwrap().value() {
                Value::Integer(n) => *n,
                _ => panic!("no FirstChar"),
            };
            let widths = pdf.get(font, b"Widths").unwrap();
            for (i, width) in widths.array().unwrap().iter().enumerate() {
                let code = first + i as i64;
                let Some(letter) = u8::try_from(code).ok().filter(u8::is_ascii_alphabetic) else {
                    continue;
                };
                let width = match pdf.resolve(width).unwrap().value() {
                    Value::Integer(n) => *n as f64,
                    Value::Real(n) => n.get(),
                    _ => 0.0,
                };
                // PowerPoint states no width for a letter it did not draw.
                if width == 0.0 {
                    continue;
                }
                let letter = char::from(letter);
                let glyphs = face
                    .shaper()
                    .shape(
                        &letter.to_string(),
                        false,
                        unicode_script::Script::Latin,
                        Features {
                            kerning: true,
                            optional_ligatures: false,
                            vertical_forms: false,
                            script_level: 0,
                        },
                    )
                    .unwrap();
                // PDF widths are whole thousandths of the font size.
                assert!(
                    (glyphs[0].advance - width).abs() <= 1.0,
                    "{letter}: {} against {width}",
                    glyphs[0].advance
                );
                compared.insert(letter);
            }
        }
    }
    // The reference slides hold a pangram, so every small letter was drawn.
    assert!(
        ('a'..='z').all(|c| compared.contains(&c)),
        "{family}: {compared:?}"
    );
}

#[test]
#[ignore = "needs the private reference decks in KERN_REFERENCE_DIR"]
fn carlito_advances_equal_calibri() {
    let Some(pdf) = fonts_pdf() else {
        return;
    };
    advances_equal(&pdf, "Calibri", "Calibri");
}

#[test]
#[ignore = "needs the reference decks: KERN_REFERENCE_DIR"]
fn stand_ins_have_the_widths_of_their_families() {
    let Some(pdf) = fonts_pdf() else {
        return;
    };
    for (family, base_font) in [
        ("Cambria", "Cambria"),
        ("Arial", "ArialMT"),
        ("Times New Roman", "TimesNewRomanPSMT"),
        ("Courier New", "CourierNewPSMT"),
    ] {
        advances_equal(&pdf, family, base_font);
    }
}

#[test]
fn a_light_family_in_bold_keeps_the_widths_of_the_regular() {
    let set = FontSet::new(Vec::new(), Arc::default());
    // PowerPoint thickens `Calibri Light` for bold and keeps its widths.
    let bold = FontRequest {
        bold: true,
        ..request("Calibri Light", "a")
    };
    let chosen = |request: &FontRequest<'_>| {
        let choices = set.choose(request).unwrap();
        choices[0].1
    };
    assert_eq!(chosen(&bold), chosen(&request("Calibri Light", "a")));
}

#[test]
fn a_heavy_family_is_stood_in_for_by_a_bold_face() {
    let set = FontSet::new(Vec::new(), Arc::default());
    let chosen = |family: &str, bold: bool| {
        let request = FontRequest {
            bold,
            ..request(family, "a")
        };
        let choices = set.choose(&request).unwrap();
        choices[0].1
    };
    // Its weight is in its name, so a run that asks for no bold still gets it.
    assert_eq!(chosen("Arial Black", false), chosen("Arial", true));
    assert_eq!(chosen("Segoe UI Black", false), chosen("Aptos", true));
    assert_eq!(
        chosen("Franklin Gothic Heavy", false),
        chosen("Aptos", true)
    );
}

#[test]
fn cambria_math_falls_to_the_bundled_maths_font() {
    let set = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let choices = set.choose(&request("Cambria Math", "𝑥∑")).unwrap();
    assert_eq!(
        choices[0].2,
        FontSource::Closest {
            instead_of: "Cambria Math".to_owned()
        }
    );
    assert_eq!(families(&set, &choices), ["STIX Two Math"]);
    let face = set.face(choices[0].1).unwrap();
    let font = skrifa::FontRef::new(face.program().0).unwrap();
    assert!(skrifa::raw::TableProvider::math(&font).is_ok());
}
