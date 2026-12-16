// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Which face new Chinese, Japanese and Korean text is set in, by its
//! language (`src/edit_text/language.rs`): a BCP 47 tag of the style, else
//! the catalog's `Lang` (ISO 32000-1, 14.9.2).
//!
//! The block is set in Courier, which has none of the characters used, so
//! each edit needs a face of the list. Every face is synthetic, maps exactly
//! the characters of `ALL` and is a member of one collection, in the order
//! its test names them: with no language the first one is taken. A face says
//! its language by the region at the end of its family name, or by the code
//! page bits of its `OS/2` table (OpenType 1.9, `ulCodePageRange`: 17
//! Japanese, 18 Chinese simplified, 19 Korean, 20 Chinese traditional).

use super::edit::base_font_of;
use super::*;
use fontkit::sfnt::{self, Glyph, SfntSpec};
use kernkraft_font::FontList;
use kernkraft_pdf::{add_text, edit_text, Follow, NewText, TextEdit, TextStyle};

const JAPANESE: u32 = 1 << 17;
const SIMPLIFIED: u32 = 1 << 18;
const KOREAN: u32 = 1 << 19;
const TRADITIONAL: u32 = 1 << 20;

/// Two Han characters, the ideographic full stop and a Cyrillic letter.
const ALL: &str = "\u{416}\u{3002}\u{65E5}\u{672C}";
const HAN: &str = "\u{65E5}\u{672C}";

/// A face of `family` with these code page bits.
type Spec = (&'static str, u32);

const COLLECTION: [Spec; 5] = [
    ("Test CJK JP", 0),
    ("Test CJK KR", 0),
    ("Test CJK SC", 0),
    ("Test CJK TC", 0),
    ("Test CJK HK", 0),
];

fn face((family, code_pages): Spec) -> Vec<u8> {
    face_named(family, family, code_pages)
}

fn face_named(family: &'static str, postscript: &'static str, code_pages: u32) -> Vec<u8> {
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
    for c in ALL.chars() {
        unicode.push((
            u16::try_from(u32::from(c)).unwrap(),
            u16::try_from(glyphs.len()).unwrap(),
        ));
        glyphs.push(Glyph {
            name: "glyph",
            advance: 1000,
            contours: square.clone(),
        });
    }
    let mut spec = SfntSpec::new(glyphs);
    spec.unicode = unicode;
    spec.family = family;
    spec.full = family;
    spec.postscript = postscript;
    spec.code_pages = code_pages;
    sfnt::build(&spec)
}

fn list_of(dir: &tempfile::TempDir, specs: &[Spec]) -> FontList {
    collection_of(dir, specs.iter().map(|&spec| face(spec)).collect())
}

fn collection_of(dir: &tempfile::TempDir, fonts: Vec<Vec<u8>>) -> FontList {
    let path = dir.path().join("cjk.ttc");
    std::fs::write(&path, sfnt::collection(&fonts)).unwrap();
    FontList::index(&[path], &NoProgress).unwrap()
}

/// A one-page document with a Courier block; `lang` is the catalog's `Lang`
/// entry as it is written.
fn document(lang: Option<&str>) -> Fixture {
    let entries = lang.map_or_else(String::new, |lang| format!("/Lang {lang}"));
    build_with_catalog("BT /F1 10 Tf 100 700 Td (Hello) Tj ET", &entries)
}

/// The family `text` is set in when it replaces the block.
fn set_in(specs: &[Spec], lang: Option<&str>, language: Option<&str>, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let list = list_of(&dir, specs);
    let doc = document(lang).open();
    let block = doc.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    let style = language.map_or_else(TextStyle::default, |tag| {
        TextStyle::default().with_language(tag)
    });
    let edit = TextEdit::new(text).with_style(style).with_fonts(&list);
    let edited = edit_text(&doc, 1, &block, &edit, &NoProgress).unwrap();
    edited.substitutions[0].family.clone()
}

fn by_tag(specs: &[Spec], language: &str) -> String {
    set_in(specs, None, Some(language), HAN)
}

#[test]
fn a_language_takes_the_member_of_its_region() {
    for (tag, family) in [
        ("ja", "Test CJK JP"),
        ("ko", "Test CJK KR"),
        ("zh-Hans", "Test CJK SC"),
        ("zh-Hant", "Test CJK TC"),
        ("zh", "Test CJK SC"),
        ("zh-CN", "Test CJK SC"),
        ("zh-SG", "Test CJK SC"),
        ("zh-TW", "Test CJK TC"),
        ("zh-HK", "Test CJK HK"),
        ("zh-MO", "Test CJK HK"),
        ("yue", "Test CJK HK"),
        ("ko-KR", "Test CJK KR"),
        ("ZH-hant", "Test CJK TC"),
    ] {
        assert_eq!(by_tag(&COLLECTION, tag), family, "{tag}");
    }
}

#[test]
fn a_script_of_the_tag_counts_before_its_region() {
    assert_eq!(by_tag(&COLLECTION, "zh-Hans-HK"), "Test CJK SC");
    assert_eq!(by_tag(&COLLECTION, "zh-Hant-CN"), "Test CJK TC");
    assert_eq!(by_tag(&COLLECTION, "zh-Hant-HK"), "Test CJK HK");
}

#[test]
fn a_region_inside_an_extension_is_not_read() {
    assert_eq!(by_tag(&COLLECTION, "zh-x-tw"), "Test CJK SC");
}

#[test]
fn with_no_language_and_no_lang_the_first_face_is_taken() {
    assert_eq!(set_in(&COLLECTION, None, None, HAN), "Test CJK JP");
}

#[test]
fn the_catalogs_lang_is_the_default() {
    let family = set_in(&COLLECTION, Some("(zh-CN)"), None, HAN);
    assert_eq!(family, "Test CJK SC");
    // As UTF-16BE, "ko".
    let family = set_in(&COLLECTION, Some("<FEFF006B006F>"), None, HAN);
    assert_eq!(family, "Test CJK KR");
}

#[test]
fn a_language_given_counts_before_the_catalogs_lang() {
    let family = set_in(&COLLECTION, Some("(zh-CN)"), Some("ko"), HAN);
    assert_eq!(family, "Test CJK KR");
    let family = set_in(&COLLECTION, Some("(zh-CN)"), Some("en"), HAN);
    assert_eq!(family, "Test CJK JP");
}

#[test]
fn a_lang_that_is_no_text_string_or_names_no_language_changes_nothing() {
    for lang in ["7", "()", "/zh-CN"] {
        let family = set_in(&COLLECTION, Some(lang), None, HAN);
        assert_eq!(family, "Test CJK JP", "{lang}");
    }
}

#[test]
fn with_no_face_for_the_language_the_order_is_unchanged() {
    let specs = [("Test CJK SC", 0), ("Test CJK TC", 0)];
    assert_eq!(by_tag(&specs, "ja"), "Test CJK SC");
}

#[test]
fn hong_kong_and_taiwan_stand_in_for_each_other() {
    let no_hk = [("Test CJK JP", 0), ("Test CJK TC", 0)];
    assert_eq!(by_tag(&no_hk, "zh-HK"), "Test CJK TC");
    let no_tc = [("Test CJK JP", 0), ("Test CJK HK", 0)];
    assert_eq!(by_tag(&no_tc, "zh-TW"), "Test CJK HK");
}

#[test]
fn a_face_with_no_region_in_its_name_is_matched_by_its_code_pages() {
    let specs = [
        ("Plain", 0),
        ("Mincho", JAPANESE),
        ("Batang", KOREAN),
        ("Song", SIMPLIFIED),
        ("Ming", TRADITIONAL),
    ];
    assert_eq!(by_tag(&specs, "ja"), "Mincho");
    assert_eq!(by_tag(&specs, "ko"), "Batang");
    assert_eq!(by_tag(&specs, "zh-Hans"), "Song");
    assert_eq!(by_tag(&specs, "zh-Hant"), "Ming");
    assert_eq!(by_tag(&specs, "zh-HK"), "Ming");
}

#[test]
fn a_region_in_the_name_counts_before_the_code_pages() {
    // A pan-CJK face declares several code pages under a name of one region.
    let pan = JAPANESE | SIMPLIFIED | KOREAN;
    let specs = [("Test CJK JP", pan), ("Test CJK SC", pan)];
    assert_eq!(by_tag(&specs, "zh-Hans"), "Test CJK SC");
    assert_eq!(by_tag(&specs, "ja"), "Test CJK JP");
    let specs = [("Plain", 0), ("Test CJK JP", pan)];
    assert_eq!(by_tag(&specs, "zh-Hans"), "Plain");
    let specs = [("Song", SIMPLIFIED), ("Test CJK SC", 0)];
    assert_eq!(by_tag(&specs, "zh-Hans"), "Test CJK SC");
}

#[test]
fn cjk_punctuation_alone_takes_the_languages_face() {
    let family = set_in(&COLLECTION, None, Some("zh-Hans"), "\u{3002}");
    assert_eq!(family, "Test CJK SC");
}

#[test]
fn text_of_no_cjk_character_is_not_placed_by_language() {
    // `SC` also ends the names of small capitals families.
    let specs = [("Plain", 0), ("Caps SC", 0)];
    let family = set_in(&specs, Some("(zh-CN)"), None, "\u{416}");
    assert_eq!(family, "Plain");
}

#[test]
fn added_text_takes_the_face_of_its_language() {
    let dir = tempfile::tempdir().unwrap();
    let list = list_of(&dir, &COLLECTION);
    let doc = document(Some("(ko)")).open();
    let page = doc.text_page(1, &NoProgress).unwrap();
    for (language, family) in [(None, "Test CJK KR"), (Some("zh-TW"), "Test CJK TC")] {
        let style = language.map_or_else(TextStyle::default, |tag: &str| {
            TextStyle::default().with_language(tag)
        });
        let new = NewText::new(HAN, (0.25, 0.2), 0.5)
            .with_style(style)
            .with_fonts(&list);
        let added = add_text(&doc, 1, Follow::Nearest(&page), &new, &NoProgress).unwrap();
        assert_eq!(added.family, family);
    }
}

#[test]
fn a_named_family_gives_its_face_of_the_language() {
    let dir = tempfile::tempdir().unwrap();
    let faces = vec![
        face_named("Han", "Han-Japanese", JAPANESE),
        face_named("Han", "Han-Simplified", SIMPLIFIED),
    ];
    let list = collection_of(&dir, faces);
    let doc = document(None).open();
    let block = doc.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    let style = TextStyle::default()
        .with_family("Han")
        .with_language("zh-Hans");
    let edit = TextEdit::new(HAN).with_style(style).with_fonts(&list);
    let edited = edit_text(&doc, 1, &block, &edit, &NoProgress).unwrap();
    let base = base_font_of(&edited.document, b"KernFont1");
    assert!(base.ends_with("+Han-Simplified"), "{base}");
}

/// The block's own font names a face of the list, which with no language is
/// the one taken; a language counts before it.
#[test]
fn the_language_counts_before_the_face_the_blocks_font_names() {
    let dir = tempfile::tempdir().unwrap();
    let list = list_of(&dir, &[("TestCJKsc", SIMPLIFIED), ("TestCJKjp", JAPANESE)]);
    // A font with no widths cannot be used again, so a face is embedded.
    let fixture = build(
        "BT /F2 10 Tf 100 700 Td (Hello) Tj ET",
        "/F2 61 0 R",
        "",
        None,
        &[(
            61,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /TestCJKjp >>",
        )],
    );
    let doc = fixture.open();
    let block = doc.text_page(1, &NoProgress).unwrap().blocks.remove(0);
    for (language, family) in [(None, "TestCJKjp"), (Some("zh-CN"), "TestCJKsc")] {
        let style = language.map_or_else(TextStyle::default, |tag: &str| {
            TextStyle::default().with_language(tag)
        });
        let edit = TextEdit::new(HAN).with_style(style).with_fonts(&list);
        let edited = edit_text(&doc, 1, &block, &edit, &NoProgress).unwrap();
        assert_eq!(edited.substitutions[0].family, family);
    }
}
