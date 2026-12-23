// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! New decks from Kern's own themes.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use kernkraft_fs::NoProgress;
use kernkraft_pptx::{new_deck, themes, Deck, OpenOptions};

fn path(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("new-{name}.pptx"));
    let _ = fs::remove_file(&path);
    path
}

#[test]
fn there_are_eight_themes_of_different_names_and_looks() {
    let names: BTreeSet<&str> = themes().iter().map(|t| t.name).collect();
    let looks: BTreeSet<_> = themes().iter().map(|t| (t.colours, t.fonts)).collect();
    assert_eq!((names.len(), looks.len()), (8, 8));
}

#[test]
fn every_theme_makes_a_deck_of_one_title_slide_and_the_eleven_layouts() {
    // ECMA-376 Part 1, `ST_SlideLayoutType`, for PowerPoint's usual eleven.
    let kinds = [
        "title",
        "obj",
        "secHead",
        "twoObj",
        "twoTxTwoObj",
        "titleOnly",
        "blank",
        "objTx",
        "picTx",
        "vertTx",
        "vertTitleAndTx",
    ];
    for theme in themes() {
        let path = path(theme.name);
        new_deck(theme.name, 960.0, 540.0, &path).unwrap();
        let mut deck = Deck::open(&path, &OpenOptions::default(), &NoProgress).unwrap();
        assert_eq!(deck.size(), (960.0, 540.0));
        let held: Vec<String> = deck
            .layouts()
            .unwrap()
            .into_iter()
            .map(|l| l.kind)
            .collect();
        assert_eq!(held, kinds);
        let slides: Vec<_> = deck.slides().map(|s| s.id).collect();
        assert_eq!(slides.len(), 1);
        deck.layers(slides[0]).unwrap();
        assert_eq!(deck.problems(), [], "{}", theme.name);
    }
}

#[test]
fn a_new_deck_never_replaces_a_file_and_refuses_what_it_cannot_make() {
    let path = path("refused");
    let theme = themes()[0].name;
    assert!(new_deck("no such theme", 960.0, 540.0, &path).is_err());
    assert!(new_deck(theme, 1.0, 540.0, &path).is_err());
    assert!(!path.exists());
    fs::write(&path, b"mine").unwrap();
    assert!(new_deck(theme, 960.0, 540.0, &path).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"mine");
}
