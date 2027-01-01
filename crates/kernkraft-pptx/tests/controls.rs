// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A slide's labels, text boxes and command buttons: read from their stored
//! forms, drawn from them, set and written back.

#![allow(clippy::unwrap_used)]

mod common;

use common::controls::deck;
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    ControlAlign, ControlChange, ControlKind, Deck, EditSession, Kind, ObjectOp, Op, PptxError,
    SlideControl, SlideId,
};
use kernkraft_scene::Step;

const SLIDE: SlideId = SlideId(256);

fn session() -> EditSession {
    EditSession::new(deck().open())
}

fn set(edit: &mut EditSession, shape: u32, change: ControlChange) -> Result<(), PptxError> {
    edit.apply(Op::Object {
        slide: SLIDE,
        op: ObjectOp::SetControl { shape, change },
    })
    .map(|_| ())
}

fn caption(words: &str) -> ControlChange {
    ControlChange {
        caption: Some(words.to_owned()),
        ..ControlChange::default()
    }
}

fn typed(words: &str) -> ControlChange {
    ControlChange {
        text: Some(words.to_owned()),
        ..ControlChange::default()
    }
}

fn held(deck: &mut Deck) -> Vec<SlideControl> {
    deck.controls(SLIDE).unwrap()
}

/// How much of the layer holding `shape` is drawn: its glyphs and its fills.
fn drawn(deck: &mut Deck, shape: u32) -> (usize, usize) {
    let slide = deck.layers(SLIDE).unwrap();
    let layer = slide
        .layers
        .iter()
        .find(|l| l.shape == shape && l.kind == Kind::Control)
        .unwrap();
    let glyphs = layer
        .scene
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::Glyphs { glyphs, .. } => Some(glyphs.len()),
            _ => None,
        })
        .sum();
    let fills = layer
        .scene
        .steps
        .iter()
        .filter(|s| matches!(s, Step::Fill { .. }))
        .count();
    (glyphs, fills)
}

#[test]
fn controls_are_read_with_their_properties_and_places() {
    let mut deck = deck().open();
    let held = held(&mut deck);
    let names: Vec<(&str, ControlKind, u32)> = held
        .iter()
        .map(|c| (c.name.as_str(), c.kind, c.shape))
        .collect();
    assert_eq!(
        names,
        [
            ("Label1", ControlKind::Label, 4),
            ("TextBox1", ControlKind::TextBox, 5),
            ("CommandButton1", ControlKind::CommandButton, 6),
        ]
    );
    let label = &held[0];
    assert_eq!(
        (label.caption.as_str(), label.fore_colour, label.back_colour),
        ("Label1", 0x8000_0008, 0x8000_0005)
    );
    assert_eq!((label.font.name.as_str(), label.font.size), ("Arial", 14.0));
    assert_eq!(label.align, ControlAlign::Left);
    assert!(label.opaque && label.wraps);
    let text_box = &held[1];
    assert_eq!(
        (text_box.text.as_str(), text_box.caption.as_str()),
        ("", "")
    );
    assert_eq!(text_box.back_colour, 0x8000_0005);
    let button = &held[2];
    assert_eq!(button.caption, "Greet me");
    assert_eq!(button.align, ControlAlign::Centre);
    let place = button.bounds.unwrap();
    assert_eq!(
        (place.x, place.y, place.width, place.height),
        (40.0, 200.0, 120.0, 60.0)
    );
}

#[test]
fn each_control_is_drawn_from_what_it_holds() {
    let mut deck = deck().open();
    // "Label1", an empty box with its edge, and "Greet me" less its space.
    assert_eq!(drawn(&mut deck, 4).0, 6);
    // The box and the four strips of its edge.
    assert_eq!(drawn(&mut deck, 5), (0, 5));
    assert!(drawn(&mut deck, 6).0 >= 7);
    assert!(deck.problems().is_empty(), "{:?}", deck.problems());
}

#[test]
fn a_change_is_drawn_undone_and_saved() {
    let mut edit = session();
    let before = drawn(edit.deck_mut(), 4);
    set(&mut edit, 5, typed("Ada")).unwrap();
    set(&mut edit, 4, caption("Hello, Ada")).unwrap();
    let after = drawn(edit.deck_mut(), 4);
    assert!(after.0 > before.0, "{before:?} {after:?}");
    assert_eq!(held(edit.deck_mut())[1].text, "Ada");
    assert_eq!(held(edit.deck_mut())[0].caption, "Hello, Ada");
    // The other properties stay as they were.
    assert_eq!(held(edit.deck_mut())[0].font.size, 14.0);

    edit.undo().unwrap();
    assert_eq!(held(edit.deck_mut())[0].caption, "Label1");
    assert_eq!(drawn(edit.deck_mut(), 4), before);
    edit.redo().unwrap();
    assert_eq!(drawn(edit.deck_mut(), 4), after);

    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("{}-controls.pptx", std::process::id()));
    edit.save_as(&path, kernkraft_pptx::DeckKind::Pptx, true, &[])
        .unwrap();
    let mut reopened = Deck::open(&path, &Default::default(), &NoProgress).unwrap();
    let held = held(&mut reopened);
    assert_eq!(held[0].caption, "Hello, Ada");
    assert_eq!(held[1].text, "Ada");
    assert_eq!(held[2].caption, "Greet me");
    assert!(reopened.problems().is_empty(), "{:?}", reopened.problems());
}

#[test]
fn a_text_box_takes_text_and_the_others_a_caption() {
    let mut edit = session();
    for (shape, change) in [(5, caption("No")), (4, typed("No")), (6, typed("No"))] {
        assert!(matches!(
            set(&mut edit, shape, change),
            Err(PptxError::BadValue(_))
        ));
    }
    assert!(matches!(
        set(&mut edit, 9, caption("No")),
        Err(PptxError::NoShape(9))
    ));
    assert!(edit.undo().is_none());
}
