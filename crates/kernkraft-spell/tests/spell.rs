// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;

use kernkraft_fs::{NoProgress, Progress};
use kernkraft_spell::{utf16_places, DictionarySource, SpellError, Speller, TextKind, UserWords};

fn bundled() -> Speller {
    Speller::new(vec![DictionarySource::Bundled], UserWords::default())
}

fn marked(speller: &Speller, text: &str, language: &str, kind: TextKind) -> Vec<String> {
    speller
        .check(text, language, kind, &NoProgress)
        .unwrap()
        .into_iter()
        .map(|m| {
            assert_eq!(&text[m.range.clone()], m.word);
            m.word
        })
        .collect()
}

fn us(text: &str) -> Vec<String> {
    marked(&bundled(), text, "en-US", TextKind::Plain)
}

/// A dictionary of `words` in `folder`, whose affix file is `affix`.
fn write(folder: &Path, name: &str, affix: &[u8], words: &[u8]) {
    fs::write(folder.join(format!("{name}.aff")), affix).unwrap();
    fs::write(folder.join(format!("{name}.dic")), words).unwrap();
}

#[test]
fn english_of_both_kinds_is_bundled() {
    let speller = bundled();
    let tags: Vec<String> = speller.languages().into_iter().map(|l| l.tag).collect();
    assert_eq!(tags, ["en-US", "en-GB"]);
    let text = "The colour of the color.";
    assert_eq!(marked(&speller, text, "en-US", TextKind::Plain), ["colour"]);
    assert_eq!(marked(&speller, text, "en-GB", TextKind::Plain), ["color"]);
    assert!(speller.problems().is_empty());
}

#[test]
fn a_misspelt_word_is_given_where_it_stands() {
    let found = bundled()
        .check("Ünd the qick fox", "en-US", TextKind::Plain, &NoProgress)
        .unwrap();
    let qick = found.iter().find(|m| m.word == "qick").unwrap();
    assert_eq!(qick.range, 9..13);
}

#[test]
fn possessives_hyphens_and_numbers() {
    assert_eq!(
        us("John's well-known dog\u{2019}s bone, James' 3rd of the 1990s."),
        [""; 0]
    );
    // Only the part that is wrong is marked.
    assert_eq!(us("a well-knwon fact"), ["knwon"]);
    assert_eq!(us("A4 paper, 42 pages, x86_64, v2.1"), [""; 0]);
}

#[test]
fn an_address_or_path_is_not_a_word() {
    let text = "Mail bob.smithe@exmple.org, see https://exmple.org/pgae or www.exmple.org, \
                open /usr/lcal/bni, ./bulid.sh, src/mian.rs and C:\\Uesrs\\me, or exmple.org. \
                #hashtga @someuesr snake_csae";
    assert_eq!(us(text), [""; 0]);
    // A stroke between two words does not make a path, and the stop that
    // ends a sentence does not make an address.
    assert_eq!(us("this and/or thta. Then wrods."), ["thta", "wrods"]);
}

#[test]
fn markdown_code_is_skipped() {
    let text = "---\ntitel: Nots\n---\n\
                # A headnig\n\n\
                Run `cargo bulid` and $x_{idx} + yval$ now <span class=\"clss\">here</span>.\n\n\
                ```sh\nmkidr bulid\n```\n\n\
                \x20   indnted code\n\n\
                See [the gudie](docs/setup-gudie.md) and ![a pictrue](img/pictrue.png).\n\n\
                [ref]: docs/othre.md\n";
    assert_eq!(
        marked(&bundled(), text, "en-US", TextKind::Markdown),
        ["headnig", "gudie", "pictrue"]
    );
}

#[test]
fn no_dictionary_means_no_marks_and_one_notice() {
    let speller = bundled();
    let asked = speller.check(
        "Ein Wort und noch eins",
        "de-DE",
        TextKind::Plain,
        &NoProgress,
    );
    assert_eq!(asked, Err(SpellError::NoDictionary("de-DE".to_owned())));
    // Text in no language is left alone, without a notice.
    for none in ["", "x-none", "zxx"] {
        assert_eq!(
            marked(&speller, "qqqq zzzz", none, TextKind::Plain),
            [""; 0]
        );
    }
}

#[test]
fn a_dictionary_with_a_bad_affix_file_is_an_error_not_a_panic() {
    let folder = tempfile::tempdir().unwrap();
    write(
        folder.path(),
        "xx_XX",
        b"SET UTF-8\nSFX A Y 9\n",
        b"1\nword\n",
    );
    write(folder.path(), "yy_YY", b"SET EBCDIC\n", b"1\nword\n");
    let speller = Speller::new(
        vec![DictionarySource::Folder(folder.path().to_owned())],
        UserWords::default(),
    );
    let check = |language| speller.check("word", language, TextKind::Plain, &NoProgress);
    assert!(matches!(
        check("xx-XX"),
        Err(SpellError::BadDictionary { .. })
    ));
    assert!(matches!(check("yy-YY"), Err(SpellError::Encoding { .. })));
}

#[test]
fn a_dictionary_in_an_8_bit_encoding_is_read() {
    let folder = tempfile::tempdir().unwrap();
    // ISO 8859-1: 0xE9 is é. ISO 8859-2: 0xB3 is ł.
    write(folder.path(), "fr_XX", b"SET ISO8859-1\n", b"1\ncaf\xe9\n");
    write(folder.path(), "pl_XX", b"SET ISO8859-2\n", b"1\n\xb3awka\n");
    let speller = Speller::new(
        vec![DictionarySource::Folder(folder.path().to_owned())],
        UserWords::default(),
    );
    assert_eq!(
        marked(&speller, "café cafe", "fr-XX", TextKind::Plain),
        ["cafe"]
    );
    assert_eq!(
        marked(&speller, "ławka lawka", "pl-XX", TextKind::Plain),
        ["lawka"]
    );
    // A decomposed é is the same letter.
    assert_eq!(
        marked(&speller, "cafe\u{301}", "fr-XX", TextKind::Plain),
        [""; 0]
    );
}

#[test]
fn a_file_the_user_picked_brings_its_affix_file_along() {
    let folder = tempfile::tempdir().unwrap();
    write(folder.path(), "nl_XX", b"SET UTF-8\n", b"1\nhuis\n");
    for picked in ["nl_XX.dic", "nl_XX.aff"] {
        let speller = Speller::new(
            vec![DictionarySource::File(folder.path().join(picked))],
            UserWords::default(),
        );
        assert_eq!(
            marked(&speller, "huis hius", "nl-XX", TextKind::Plain),
            ["hius"]
        );
    }
    let speller = Speller::new(
        vec![DictionarySource::File(folder.path().join("gone.dic"))],
        UserWords::default(),
    );
    assert!(speller.languages().is_empty());
    assert!(matches!(
        speller.problems(),
        [SpellError::Unreadable { .. }]
    ));
}

#[test]
fn the_earlier_source_wins_and_a_tag_finds_its_dictionary() {
    let folder = tempfile::tempdir().unwrap();
    write(folder.path(), "en_US", b"SET UTF-8\n", b"1\nzorble\n");
    write(folder.path(), "de_DE_frami", b"SET UTF-8\n", b"1\nHaus\n");
    let speller = Speller::new(
        vec![
            DictionarySource::Bundled,
            DictionarySource::Folder(folder.path().to_owned()),
        ],
        UserWords::default(),
    );
    assert_eq!(
        marked(&speller, "zorble", "en-US", TextKind::Plain),
        ["zorble"]
    );
    assert_eq!(marked(&speller, "Haus", "de-DE", TextKind::Plain), [""; 0]);
    // A language with no region takes its first dictionary: en-US.
    assert_eq!(
        marked(&speller, "color colour", "en", TextKind::Plain),
        ["colour"]
    );
    // Another region of a language is another language.
    assert_eq!(
        speller.check("Haus", "de-CH", TextKind::Plain, &NoProgress),
        Err(SpellError::NoDictionary("de-CH".to_owned()))
    );
}

#[test]
fn user_words_are_checked_in_every_case_form() {
    let speller = Speller::new(
        vec![DictionarySource::Bundled],
        UserWords::new(["kernkraft", "Sricharan", "qEMU"]),
    );
    let check = |text| marked(&speller, text, "en-US", TextKind::Plain);
    assert_eq!(check("kernkraft Kernkraft KERNKRAFT kernkraft's"), [""; 0]);
    assert_eq!(check("Sricharan SRICHARAN Sricharan\u{2019}s"), [""; 0]);
    assert_eq!(check("sricharan"), ["sricharan"]);
    assert_eq!(check("qEMU QEMU"), [""; 0]);
    assert_eq!(check("Qemu"), ["Qemu"]);
    speller.set_words(UserWords::default());
    assert_eq!(check("kernkraft"), ["kernkraft"]);
}

#[test]
fn suggestions_give_the_meant_word_and_keep_the_apostrophe() {
    let speller = bundled();
    let found = speller.suggest("recieve", "en-US", 5).unwrap();
    assert!(found.len() <= 5);
    assert!(found.contains(&"receive".to_owned()), "{found:?}");
    let found = speller.suggest("dosn\u{2019}t", "en-US", 5).unwrap();
    assert!(found.contains(&"doesn\u{2019}t".to_owned()), "{found:?}");
}

struct Cancelled;

impl Progress for Cancelled {
    fn report(&self, _done: u64, _total: u64, _stage: &str) {}

    fn is_cancelled(&self) -> bool {
        true
    }
}

#[test]
fn a_cancelled_check_stops() {
    let asked = bundled().check("some words", "en-US", TextKind::Plain, &Cancelled);
    assert_eq!(asked, Err(SpellError::Cancelled));
}

#[test]
fn places_are_counted_in_utf16_code_units() {
    let text = "😀 teh cat, teh";
    let speller = Speller::new(vec![DictionarySource::Bundled], UserWords::default());
    let words = speller
        .check(text, "en-US", TextKind::Plain, &NoProgress)
        .unwrap();
    let places: Vec<_> = utf16_places(text, words)
        .into_iter()
        .map(|w| (w.range.start, w.range.end, w.word))
        .collect();
    assert_eq!(
        places,
        [(3, 6, "teh".to_owned()), (12, 15, "teh".to_owned())]
    );
}

#[test]
fn a_capitalised_slip_offers_the_lowercase_words_first() {
    let speller = bundled();
    let lower = speller.suggest("teh", "en-US", 10).unwrap();
    assert_eq!(lower[0], "the", "{lower:?}");
    let found = speller.suggest("Teh", "en-US", 10).unwrap();
    assert_eq!(found[0], "The", "{found:?}");
    assert!(found.len() <= 10);
    let mut once = found.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), found.len(), "{found:?}");
    // A name keeps its own matches.
    let found = speller.suggest("Lundon", "en-GB", 10).unwrap();
    assert!(found.contains(&"London".to_owned()), "{found:?}");
    // All capitals is no capitalised slip.
    let capitals = speller.suggest("TEH", "en-US", 10).unwrap();
    assert!(!capitals.contains(&"The".to_owned()), "{capitals:?}");
}
