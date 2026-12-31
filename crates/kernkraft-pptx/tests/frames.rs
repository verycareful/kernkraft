// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A moment of a slide's animations as pictures to place: the move from where
//! each part rests to where it stands, its opacity and what of it shows.

#![allow(clippy::unwrap_used)]

mod common;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_pptx::{
    AnimationTarget as Target, Deck, Frame, LayerFrame, ShowState, SlideId, TargetPart,
};
use kernkraft_scene::{Step, Transform};

const SLIDE: SlideId = SlideId(256);

/// A red box 100 by 50 points at (100, 100) of a 720 by 540 slide.
fn boxed() -> String {
    shape(2, "", &format!("{}{RED}", xfrm(100, 100, 100, 50)), "")
}

fn deck(shapes: &str, after: &str) -> Deck {
    let mut slide = Slide::with(shapes);
    slide.after = after.to_owned();
    Builder::new(vec![slide]).open()
}

/// Shape 2, or its paragraph 1, appears at the first click.
fn appear(target: &str) -> String {
    format!(
        "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" nodeType=\"tmRoot\"><p:childTnLst>\
         <p:seq><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>\
         <p:par><p:cTn id=\"3\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst>\
         <p:par><p:cTn id=\"4\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
         <p:set><p:cBhvr><p:cTn id=\"5\" dur=\"1\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"2\">{target}</p:spTgt></p:tgtEl>\
         <p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr>\
         <p:to><p:strVal val=\"visible\"/></p:to></p:set>\
         </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>\
         </p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"
    )
}

fn at(deck: &mut Deck, step: usize) -> Frame {
    let timeline = deck.timeline(SLIDE).unwrap();
    let state = ShowState {
        step,
        fired: Vec::new(),
    };
    timeline.at(&state, 1000.0)
}

/// A frame holding shape 2 at `centre` and `size` in slide fractions.
fn moved(centre: (f64, f64), size: (f64, f64), rotation: f64, opacity: f64) -> Frame {
    Frame {
        layers: vec![LayerFrame {
            target: Target {
                shape: 2,
                part: TargetPart::Shape,
            },
            visible: true,
            opacity,
            centre,
            size,
            rotation,
            clip: None,
            tints: Vec::new(),
            styles: Default::default(),
        }],
    }
}

fn mapped(t: &Transform, (x, y): (f64, f64)) -> (f64, f64) {
    t.apply((x, y))
}

fn close(found: (f64, f64), wanted: (f64, f64)) {
    assert!(
        (found.0 - wanted.0).abs() < 1e-6 && (found.1 - wanted.1).abs() < 1e-6,
        "{found:?} is not {wanted:?}"
    );
}

#[test]
fn a_shape_is_hidden_until_the_click_that_brings_it() {
    let mut deck = deck(&boxed(), &appear(""));
    let before = at(&mut deck, 0);
    let found = deck.shape_frames(SLIDE, &before).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].shape, 2);
    assert_eq!(found[0].pieces.len(), 1);
    assert_eq!(found[0].pieces[0].part, None);
    assert!(!found[0].pieces[0].visible);
    let after = at(&mut deck, 1);
    let found = deck.shape_frames(SLIDE, &after).unwrap();
    assert!(found[0].pieces[0].visible);
}

fn fills(steps: &[Step]) -> usize {
    steps
        .iter()
        .map(|s| match s {
            Step::Fill { .. } => 1,
            Step::Group { steps, .. } => fills(steps),
            _ => 0,
        })
        .sum()
}

#[test]
fn a_still_picture_leaves_out_what_has_not_arrived() {
    let mut deck = deck(&boxed(), &appear(""));
    let before = at(&mut deck, 0);
    assert_eq!(fills(&deck.still(SLIDE, &before).unwrap()), 0);
    let after = at(&mut deck, 1);
    assert_eq!(fills(&deck.still(SLIDE, &after).unwrap()), 1);
}

#[test]
fn a_moved_shape_is_carried_from_where_it_rests() {
    let mut deck = deck(&boxed(), "");
    // Centred on the slide, at twice its size.
    let frame = moved((0.5, 0.5), (200.0 / 720.0, 100.0 / 540.0), 0.0, 0.5);
    let found = deck.shape_frames(SLIDE, &frame).unwrap();
    let piece = &found[0].pieces[0];
    // The box's top left corner and centre.
    close(mapped(&piece.transform, (100.0, 100.0)), (260.0, 220.0));
    close(mapped(&piece.transform, (150.0, 125.0)), (360.0, 270.0));
    assert_eq!(piece.opacity, 0.5);
    let steps = deck.still(SLIDE, &frame).unwrap();
    let still = kernkraft_scene::Layer::new(kernkraft_scene::LayerId(0), steps).unwrap();
    let b = still.bounds;
    close((b.x, b.y), (260.0, 220.0));
    close((b.width, b.height), (200.0, 100.0));
}

#[test]
fn an_added_turn_is_about_the_middle() {
    let mut deck = deck(&boxed(), "");
    let frame = moved(
        (150.0 / 720.0, 125.0 / 540.0),
        (100.0 / 720.0, 50.0 / 540.0),
        90.0,
        1.0,
    );
    let found = deck.shape_frames(SLIDE, &frame).unwrap();
    // A quarter turn clockwise takes the top left corner to the top right.
    close(
        mapped(&found[0].pieces[0].transform, (100.0, 100.0)),
        (175.0, 75.0),
    );
}

#[test]
fn a_paragraph_build_moves_only_its_paragraph() {
    let paragraphs: String = ["one", "two"]
        .iter()
        .map(|t| format!("<a:p><a:r><a:t>{t}</a:t></a:r></a:p>"))
        .collect();
    let shape = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Box\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr>{}{RED}</p:spPr><p:txBody><a:bodyPr/>{paragraphs}</p:txBody></p:sp>",
        xfrm(100, 100, 300, 200)
    );
    let mut deck = deck(
        &shape,
        &appear("<p:txEl><p:pRg st=\"1\" end=\"1\"/></p:txEl>"),
    );
    let before = at(&mut deck, 0);
    let found = deck.shape_frames(SLIDE, &before).unwrap();
    let pieces: Vec<_> = found[0]
        .pieces
        .iter()
        .map(|p| (p.part, p.visible))
        .collect();
    assert_eq!(
        pieces,
        [
            (Some(TargetPart::Background), true),
            (Some(TargetPart::Paragraphs(0, 0)), true),
            (Some(TargetPart::Paragraphs(1, 1)), false),
        ]
    );
    let steps = deck.still(SLIDE, &before).unwrap();
    let mut letters = 0;
    fn count(steps: &[Step], letters: &mut usize) {
        for s in steps {
            match s {
                Step::Glyphs { glyphs, .. } => *letters += glyphs.len(),
                Step::Group { steps, .. } => count(steps, letters),
                _ => {}
            }
        }
    }
    count(&steps, &mut letters);
    assert_eq!(letters, 3);
}

/// Boxes 2 and 3 in group 4, where the group's inner points are the slide's
/// halved: box 2 shows at (50, 50) and box 3 at (200, 50), each 50 by 25.
fn grouped() -> String {
    let inner = |id, x| shape(id, "", &format!("{}{RED}", xfrm(x, 100, 100, 50)), "");
    let emu = |points: i64| points * 12_700;
    format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"4\" name=\"Group 4\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
         <p:grpSpPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/>\
         <a:chOff x=\"{}\" y=\"{}\"/><a:chExt cx=\"{}\" cy=\"{}\"/></a:xfrm></p:grpSpPr>{}{}</p:grpSp>",
        emu(50),
        emu(50),
        emu(200),
        emu(25),
        emu(100),
        emu(100),
        emu(400),
        emu(50),
        inner(2, 100),
        inner(3, 400)
    )
}

#[test]
fn a_shape_inside_a_group_arrives_on_its_own() {
    let mut deck = deck(&grouped(), &appear(""));
    let before = at(&mut deck, 0);
    let found = deck.shape_frames(SLIDE, &before).unwrap();
    assert_eq!((found.len(), found[0].shape), (1, 4));
    let pieces: Vec<(Option<TargetPart>, bool)> = found[0]
        .pieces
        .iter()
        .map(|p| (p.part, p.visible))
        .collect();
    assert_eq!(
        pieces,
        [
            (Some(TargetPart::Member(2)), false),
            (Some(TargetPart::Member(3)), true)
        ]
    );
    assert_eq!(fills(&deck.still(SLIDE, &before).unwrap()), 1);
    let after = at(&mut deck, 1);
    assert_eq!(fills(&deck.still(SLIDE, &after).unwrap()), 2);
    let alone = deck.layer_part(SLIDE, 4, TargetPart::Member(3)).unwrap();
    let b = alone.bounds;
    close((b.x, b.y), (200.0, 50.0));
    close((b.width, b.height), (50.0, 25.0));
}

#[test]
fn a_moved_member_is_carried_from_its_own_place() {
    let mut deck = deck(&grouped(), "");
    // Box 2 centred on the slide, at its own size.
    let frame = moved((0.5, 0.5), (50.0 / 720.0, 25.0 / 540.0), 0.0, 1.0);
    let found = deck.shape_frames(SLIDE, &frame).unwrap();
    close(
        mapped(&found[0].pieces[0].transform, (75.0, 62.5)),
        (360.0, 270.0),
    );
    close(
        mapped(&found[0].pieces[1].transform, (225.0, 62.5)),
        (225.0, 62.5),
    );
}
