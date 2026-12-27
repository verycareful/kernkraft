// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Morph (MS-PPTX `p159:morph`): expected places and colours are worked by
//! hand, halfway being halfway in eased time.

#![allow(clippy::unwrap_used)]

mod common;

use common::{shape, xfrm, Builder, Slide};
use kernkraft_pptx::{Morph, MorphFrame, MorphLayer, Origin, SlideId};
use kernkraft_scene::{Paint, Rect, Rgba, Step};

const FIRST: SlideId = SlideId(256);
const SECOND: SlideId = SlideId(257);
const LENGTH: f64 = 2000.0;

fn fill(rgb: &str) -> String {
    format!("<a:solidFill><a:srgbClr val=\"{rgb}\"/></a:solidFill>")
}

fn named(id: u32, name: &str, place: [i64; 4], rgb: &str, text: &str) -> String {
    let [x, y, cx, cy] = place;
    let properties = format!("{}{}", xfrm(x, y, cx, cy), fill(rgb));
    shape(id, "", &properties, text).replace(&format!("Shape {id}"), name)
}

fn plain(id: u32, x: i64, y: i64, rgb: &str) -> String {
    named(id, &format!("Shape {id}"), [x, y, 100, 50], rgb, "")
}

fn morph_to(by: &str, shapes: &str) -> Slide {
    let mut slide = Slide::with(shapes);
    slide.after = format!(
        "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
         <mc:Choice xmlns:p159=\"http://schemas.microsoft.com/office/powerpoint/2015/09/main\" Requires=\"p159\">\
         <p:transition xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" p14:dur=\"2000\">\
         <p159:morph option=\"{by}\"/></p:transition></mc:Choice></mc:AlternateContent>"
    );
    slide
}

fn morph(by: &str, from: &str, to: &str) -> Morph {
    let builder = Builder::new(vec![Slide::with(from), morph_to(by, to)]);
    let mut deck = builder.open();
    deck.morph(FIRST, SECOND).unwrap()
}

fn drawn(frame: &MorphFrame) -> Vec<&MorphLayer> {
    frame
        .layers
        .iter()
        .filter(|l| l.origin == Origin::Slide)
        .collect()
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn near(found: Rect, expected: Rect) {
    let off = (found.x - expected.x).abs()
        + (found.y - expected.y).abs()
        + (found.width - expected.width).abs()
        + (found.height - expected.height).abs();
    assert!(off < 1e-6, "{found:?} is not {expected:?}");
}

fn fills(steps: &[Step], found: &mut Vec<Rgba>) {
    for step in steps {
        match step {
            Step::Fill {
                paint: Paint::Solid(colour),
                ..
            } => found.push(*colour),
            Step::Group { steps, .. } => fills(steps, found),
            _ => {}
        }
    }
}

/// Every step written out, to compare two drawings by.
fn written(steps: &[Step]) -> String {
    steps
        .iter()
        .map(|step| match step {
            Step::Fill { path, paint, rule } => format!("fill {path:?} {paint:?} {rule:?};"),
            Step::Stroke {
                path,
                paint,
                stroke,
            } => format!("stroke {path:?} {paint:?} {stroke:?};"),
            Step::Glyphs {
                glyphs,
                paint,
                transform,
                ..
            } => format!("glyphs {glyphs:?} {paint:?} {transform:?};"),
            Step::Image { placement, .. } => format!("image {placement:?};"),
            Step::Group { steps, opacity, .. } => {
                format!("group {opacity} [{}];", written(steps))
            }
        })
        .collect()
}

/// The glyphs drawn, each with the opacity of the groups around it and where
/// its transform puts it across the slide.
fn letters(steps: &[Step], opacity: f64, found: &mut Vec<(f64, f64)>) {
    for step in steps {
        match step {
            Step::Glyphs {
                glyphs, transform, ..
            } => {
                for glyph in glyphs {
                    found.push((opacity, transform.apply((glyph.x, glyph.y)).0));
                }
            }
            Step::Group {
                steps,
                opacity: own,
                ..
            } => letters(steps, opacity * own, found),
            _ => {}
        }
    }
}

#[test]
fn a_moved_shape_is_halfway_in_place_size_and_colour() {
    let morph = morph(
        "byObject",
        &named(2, "Box", [100, 100, 100, 50], "FF0000", ""),
        &named(2, "Box", [300, 200, 200, 100], "0000FF", ""),
    );
    let frame = morph.at(LENGTH / 2.0).unwrap();
    let layers = drawn(&frame);
    assert_eq!(layers.len(), 1);
    near(layers[0].rect, rect(200.0, 150.0, 150.0, 75.0));
    near(layers[0].drawn, layers[0].rect);
    assert_eq!(layers[0].opacity, 1.0);
    let mut colours = Vec::new();
    fills(&layers[0].scene.steps, &mut colours);
    // Halfway between the channels, give or take the rounding of a byte.
    let [Rgba { r, g: 0, b, a: 255 }] = colours[..] else {
        panic!("{colours:?}");
    };
    assert!(r.abs_diff(128) <= 1 && b.abs_diff(128) <= 1, "{colours:?}");
}

#[test]
fn named_pairs_win_over_likeness() {
    // By id and likeness the one saying "alpha" would go to the other; the
    // names say otherwise.
    let morph = morph(
        "byObject",
        &format!(
            "{}{}",
            named(2, "!!hero", [10, 10, 100, 50], "FF0000", "alpha"),
            named(3, "Other", [400, 10, 100, 50], "FF0000", "beta")
        ),
        &format!(
            "{}{}",
            named(2, "Other", [10, 300, 100, 50], "FF0000", "beta"),
            named(3, "!!hero", [400, 300, 100, 50], "FF0000", "alpha")
        ),
    );
    assert_eq!(
        morph.pairs(),
        vec![(Some(3), Some(2)), (Some(2), Some(3))],
        "in the order the arriving slide paints"
    );
}

#[test]
fn what_has_no_pair_fades() {
    let morph = morph(
        "byObject",
        &named(2, "Gone", [10, 10, 100, 50], "FF0000", "one"),
        &named(7, "New", [400, 300, 100, 50], "0000FF", "two"),
    );
    assert_eq!(morph.pairs(), vec![(Some(2), None), (None, Some(7))]);
    let frame = morph.at(LENGTH / 2.0).unwrap();
    let opacities: Vec<f64> = drawn(&frame).iter().map(|l| l.opacity).collect();
    assert_eq!(opacities.len(), 2);
    assert!(
        opacities.iter().all(|o| (o - 0.5).abs() < 1e-9),
        "{opacities:?}"
    );
}

#[test]
fn morph_ends_exactly_on_the_next_slide() {
    let from = format!(
        "{}{}",
        named(2, "Box", [100, 100, 100, 50], "FF0000", "moving words"),
        plain(3, 400, 20, "00FF00")
    );
    let to = format!(
        "{}{}",
        named(2, "Box", [300, 200, 200, 100], "0000FF", "words that moved"),
        plain(4, 30, 400, "FFFF00")
    );
    let builder = Builder::new(vec![Slide::with(&from), morph_to("byWord", &to)]);
    let mut deck = builder.open();
    let morph = deck.morph(FIRST, SECOND).unwrap();
    let end = morph.at(LENGTH).unwrap();
    let arriving = deck.layers(SECOND).unwrap();
    assert_eq!(end.layers.len(), arriving.layers.len());
    for (frame, slide) in end.layers.iter().zip(&arriving.layers) {
        assert_eq!(frame.opacity, 1.0);
        assert_eq!((frame.rect, frame.drawn), (slide.rect, slide.rect));
        assert_eq!(written(&frame.scene.steps), written(&slide.scene.steps));
    }
    let start = morph.at(0.0).unwrap();
    let leaving = deck.layers(FIRST).unwrap();
    assert_eq!(start.layers.len(), leaving.layers.len());
    for (frame, slide) in start.layers.iter().zip(&leaving.layers) {
        assert_eq!(frame.rect, slide.rect);
        assert_eq!(written(&frame.scene.steps), written(&slide.scene.steps));
    }
}

#[test]
fn by_word_a_shared_word_travels_and_the_rest_fade() {
    let morph = morph(
        "byWord",
        &named(2, "Box", [0, 0, 400, 100], "FF0000", "go north"),
        &named(2, "Box", [200, 0, 400, 100], "FF0000", "go south"),
    );
    let frame = morph.at(LENGTH / 2.0).unwrap();
    let mut found = Vec::new();
    letters(&drawn(&frame)[0].scene.steps, 1.0, &mut found);
    // "go" stays whole while "north" goes and "south" comes.
    let solid: Vec<f64> = found.iter().filter(|g| g.0 > 0.99).map(|g| g.1).collect();
    let faded = found.iter().filter(|g| (g.0 - 0.5).abs() < 1e-9).count();
    assert_eq!(solid.len(), 2, "{found:?}");
    assert_eq!(faded, 10, "{found:?}");
    // The box has moved 100 of its 200 points, and "go" with it.
    assert!(solid.iter().all(|x| *x > 100.0), "{solid:?}");
}

#[test]
fn a_shape_the_animations_hid_is_not_carried_over() {
    let exit = "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" nodeType=\"tmRoot\"><p:childTnLst>\
        <p:seq><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>\
        <p:par><p:cTn id=\"3\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst>\
        <p:par><p:cTn id=\"4\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
        <p:set><p:cBhvr><p:cTn id=\"5\" dur=\"1\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl>\
        <p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr>\
        <p:to><p:strVal val=\"hidden\"/></p:to></p:set>\
        </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>\
        </p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>";
    let mut from = Slide::with(&plain(2, 10, 10, "FF0000"));
    from.after = exit.to_owned();
    let builder = Builder::new(vec![
        from,
        morph_to("byObject", &plain(2, 300, 10, "FF0000")),
    ]);
    let mut deck = builder.open();
    let morph = deck.morph(FIRST, SECOND).unwrap();
    assert_eq!(morph.pairs(), vec![(None, Some(2))]);
}
