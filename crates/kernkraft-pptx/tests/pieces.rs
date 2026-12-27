// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The parts of a shape an animation moves on their own (ECMA-376 Part 1,
//! 19.3.1.26 and 19.5.77): its background, its paragraphs and its characters,
//! where characters count one for each line break and paragraph end.

#![allow(clippy::unwrap_used)]

mod common;

use common::{xfrm, Builder, Slide, RED};
use kernkraft_pptx::{Deck, SlideId, TargetPart};
use kernkraft_scene::Step;

const SLIDE: SlideId = SlideId(256);

/// A red box with the paragraphs "aaa", "bbbbb" and "cc".
fn deck() -> Deck {
    let paragraphs: String = ["aaa", "bbbbb", "cc"]
        .iter()
        .map(|t| format!("<a:p><a:r><a:t>{t}</a:t></a:r></a:p>"))
        .collect();
    let shape = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Box\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr>{}{RED}</p:spPr><p:txBody><a:bodyPr/>{paragraphs}</p:txBody></p:sp>",
        xfrm(100, 100, 300, 200)
    );
    Builder::new(vec![Slide::with(&shape)]).open()
}

fn counts(steps: &[Step], glyphs: &mut usize, fills: &mut usize) {
    for step in steps {
        match step {
            Step::Glyphs { glyphs: run, .. } => *glyphs += run.len(),
            Step::Fill { .. } => *fills += 1,
            Step::Group { steps, .. } => counts(steps, glyphs, fills),
            _ => {}
        }
    }
}

/// The glyphs and fills the part draws.
fn drawn(deck: &mut Deck, part: TargetPart) -> (usize, usize) {
    let layer = deck.layer_part(SLIDE, 2, part).unwrap();
    let (mut glyphs, mut fills) = (0, 0);
    counts(&layer.steps, &mut glyphs, &mut fills);
    (glyphs, fills)
}

#[test]
fn the_whole_shape_is_its_fill_and_all_its_letters() {
    assert_eq!(drawn(&mut deck(), TargetPart::Shape), (10, 1));
}

#[test]
fn the_background_has_no_letters() {
    assert_eq!(drawn(&mut deck(), TargetPart::Background), (0, 1));
}

#[test]
fn a_paragraph_part_is_its_letters_alone() {
    assert_eq!(drawn(&mut deck(), TargetPart::Paragraphs(1, 1)), (5, 0));
    assert_eq!(drawn(&mut deck(), TargetPart::Paragraphs(1, 2)), (7, 0));
}

#[test]
fn characters_are_counted_through_paragraph_ends() {
    // "aaa" is 0 to 2 and its end 3; "bbbbb" is 4 to 8.
    assert_eq!(drawn(&mut deck(), TargetPart::Characters(4, 5)), (2, 0));
    assert_eq!(drawn(&mut deck(), TargetPart::Characters(2, 4)), (2, 0));
}

#[test]
fn a_part_of_a_shape_that_is_not_there_is_an_error() {
    assert!(deck().layer_part(SLIDE, 9, TargetPart::Background).is_err());
}

#[test]
fn text_is_cut_into_pieces_at_every_animated_part() {
    let mut deck = deck();
    let pieces = deck
        .animation_pieces(SLIDE, 2, &[TargetPart::Paragraphs(1, 1)])
        .unwrap();
    let found: Vec<_> = pieces.iter().map(|p| (p.draw, p.follows)).collect();
    assert_eq!(
        found,
        [
            (TargetPart::Background, None),
            (TargetPart::Paragraphs(0, 0), None),
            (
                TargetPart::Paragraphs(1, 1),
                Some(TargetPart::Paragraphs(1, 1))
            ),
            (TargetPart::Paragraphs(2, 2), None),
        ]
    );
    // The paragraphs stand one under the other, inside the shape's box.
    let tops: Vec<f64> = pieces[1..].iter().map(|p| p.bounds.y).collect();
    assert!(tops.windows(2).all(|w| w[0] < w[1]), "{tops:?}");
    assert!(pieces[1..].iter().all(|p| p.bounds.x >= 90.0));
}

#[test]
fn an_animated_background_leaves_the_text_still() {
    let mut deck = deck();
    let pieces = deck
        .animation_pieces(SLIDE, 2, &[TargetPart::Background])
        .unwrap();
    let found: Vec<_> = pieces.iter().map(|p| (p.draw, p.follows)).collect();
    assert_eq!(
        found,
        [
            (TargetPart::Background, Some(TargetPart::Background)),
            (TargetPart::Paragraphs(0, 2), None),
        ]
    );
}

#[test]
fn letter_targets_cut_the_text_by_characters() {
    let mut deck = deck();
    let targets = [TargetPart::Characters(4, 4), TargetPart::Characters(5, 5)];
    let pieces = deck.animation_pieces(SLIDE, 2, &targets).unwrap();
    let found: Vec<_> = pieces.iter().map(|p| (p.draw, p.follows)).collect();
    // "cc" is 10 and 11, and its end 12.
    assert_eq!(
        found,
        [
            (TargetPart::Background, None),
            (TargetPart::Characters(0, 3), None),
            (TargetPart::Characters(4, 4), Some(targets[0])),
            (TargetPart::Characters(5, 5), Some(targets[1])),
            (TargetPart::Characters(6, 12), None),
        ]
    );
}

#[test]
fn a_shape_animated_whole_is_not_cut() {
    let mut deck = deck();
    assert!(deck
        .animation_pieces(SLIDE, 2, &[TargetPart::Shape])
        .unwrap()
        .is_empty());
}
