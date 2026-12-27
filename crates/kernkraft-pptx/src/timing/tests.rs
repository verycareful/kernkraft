// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! Expected values follow ECMA-376 Part 1, 19.5, worked by hand.

#![allow(clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use kernkraft_opc::{Limits, PartName};

use super::{tree, Clip, Fired, Frame, LayerFrame, State, TargetPart, Timeline};
use crate::xml;

/// The slide the tests play on, in points.
const SLIDE: (f64, f64) = (720.0, 540.0);
const CLOSE: f64 = 1e-6;

fn timeline(sequences: &str) -> Timeline {
    timeline_of("", sequences)
}

/// A timeline of a slide holding `slide` before its timing.
fn timeline_of(slide: &str, sequences: &str) -> Timeline {
    let text = format!(
        r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">{slide}<p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" nodeType="tmRoot"><p:childTnLst>{sequences}</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing></p:sld>"#
    );
    let part = PartName::new("/ppt/slides/slide1.xml").expect("a part name");
    let doc = xml::parse(&part, text.as_bytes(), &Limits::default()).expect("the XML");
    let tree = tree::read(&doc, &|_, _| None, &mut |what| panic!("{what}"));
    let geometry = (1..10)
        .map(|id| (id, [0.5, 0.5, 0.25, 0.2]))
        .collect::<BTreeMap<_, _>>();
    Timeline {
        tree,
        geometry,
        slide: SLIDE,
    }
}

fn main_sequence(groups: &[String]) -> Timeline {
    timeline(&format!(
        r#"<p:seq><p:cTn id="2" dur="indefinite" nodeType="mainSeq"><p:childTnLst>{}</p:childTnLst></p:cTn></p:seq>"#,
        groups.concat()
    ))
}

/// A click group holding effects, each with the time it begins at.
fn click(effects: &[(u32, String)]) -> String {
    let inner: String = effects
        .iter()
        .map(|(delay, behaviours)| {
            format!(
                r#"<p:par><p:cTn fill="hold"><p:stCondLst><p:cond delay="{delay}"/></p:stCondLst><p:childTnLst>{behaviours}</p:childTnLst></p:cTn></p:par>"#
            )
        })
        .collect();
    format!(
        r#"<p:par><p:cTn fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst>{inner}</p:childTnLst></p:cTn></p:par>"#
    )
}

fn behaviour(shape: u32, common: &str, attribute: &str) -> String {
    format!(
        r#"<p:cBhvr><p:cTn {common} fill="hold"/><p:tgtEl><p:spTgt spid="{shape}"/></p:tgtEl><p:attrNameLst><p:attrName>{attribute}</p:attrName></p:attrNameLst></p:cBhvr>"#
    )
}

fn visibility(shape: u32, value: &str, at: u32) -> String {
    format!(
        r#"<p:set><p:cBhvr><p:cTn dur="1" fill="hold"><p:stCondLst><p:cond delay="{at}"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid="{shape}"/></p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val="{value}"/></p:to></p:set>"#
    )
}

fn appear_by(shape: u32, filter: &str, duration: u32) -> String {
    format!(
        r#"{}<p:animEffect transition="in" filter="{filter}">{}</p:animEffect>"#,
        visibility(shape, "visible", 0),
        behaviour(shape, &format!(r#"dur="{duration}""#), "")
    )
}

fn layer(frame: &Frame, shape: u32) -> &LayerFrame {
    frame
        .layers
        .iter()
        .find(|l| l.target.shape == shape)
        .expect("the shape is animated")
}

fn step(step: usize) -> State {
    State {
        step,
        fired: Vec::new(),
    }
}

fn near(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() < CLOSE,
        "{found} is not {expected}"
    );
}

#[test]
fn begin_with_after_and_on_click_order() {
    let show = main_sequence(&[
        click(&[
            (0, appear_by(2, "fade", 500)),
            (0, appear_by(3, "fade", 1000)),
            (1000, appear_by(4, "fade", 500)),
        ]),
        click(&[(0, visibility(5, "visible", 0))]),
    ]);
    assert_eq!(show.clicks(), 2);
    let before = show.at(&step(0), 0.0);
    assert!((2..6).all(|s| !layer(&before, s).visible));

    let early = show.at(&step(1), 250.0);
    near(layer(&early, 2).opacity, 0.5);
    near(layer(&early, 3).opacity, 0.25);
    assert!(!layer(&early, 4).visible);

    let late = show.at(&step(1), 1250.0);
    near(layer(&late, 3).opacity, 1.0);
    near(layer(&late, 4).opacity, 0.5);
    assert!(!layer(&late, 5).visible);
    near(show.duration(1), 1500.0);

    let next = show.at(&step(2), 0.0);
    assert!((2..6).all(|s| layer(&next, s).visible));
    near(layer(&next, 4).opacity, 1.0);
}

#[test]
fn a_motion_path_point_at_half_time() {
    let motion = format!(
        r#"<p:animMotion path="M 0 0 L 0.25 0 L 0.25 0.25 E">{}</p:animMotion>"#,
        behaviour(2, r#"dur="2000""#, "ppt_x")
    );
    let show = main_sequence(&[click(&[(0, motion)])]);
    // The two legs are 180 and 135 points; half of the 315 is on the first.
    let half = show.at(&step(1), 1000.0);
    near(layer(&half, 2).centre.0, 0.5 + 157.5 / 720.0);
    near(layer(&half, 2).centre.1, 0.5);
    let end = show.at(&step(1), 2000.0);
    near(layer(&end, 2).centre.0, 0.75);
    near(layer(&end, 2).centre.1, 0.75);
}

#[test]
fn repeat_and_autoreverse() {
    let spin = format!(
        r#"<p:animRot by="21600000">{}</p:animRot>"#,
        behaviour(2, r#"dur="1000" repeatCount="2000" autoRev="1""#, "r")
    );
    let show = main_sequence(&[click(&[(0, spin)])]);
    near(show.duration(1), 4000.0);
    for (ms, angle) in [
        (500.0, 180.0),
        (1000.0, 360.0),
        (1500.0, 180.0),
        (2500.0, 180.0),
        (4000.0, 0.0),
    ] {
        near(layer(&show.at(&step(1), ms), 2).rotation, angle);
    }
}

#[test]
fn an_endless_repeat_lasts_until_the_next_click() {
    let spin = format!(
        r#"<p:animRot by="21600000">{}</p:animRot>"#,
        behaviour(2, r#"dur="1000" repeatCount="indefinite""#, "r")
    );
    let show = main_sequence(&[click(&[(0, spin)])]);
    assert!(show.duration(1).is_infinite());
    near(layer(&show.at(&step(1), 10_250.0), 2).rotation, 90.0);
}

#[test]
fn a_held_effect_does_not_keep_the_show_waiting() {
    let fade = format!(
        r#"<p:set>{}<p:to><p:strVal val="0.5"/></p:to></p:set>"#,
        behaviour(2, r#"dur="indefinite""#, "style.opacity")
    );
    let show = main_sequence(&[click(&[(0, fade)])]);
    near(show.duration(1), 0.0);
    near(layer(&show.at(&step(1), 0.0), 2).opacity, 0.5);
    near(layer(&show.at(&step(0), 0.0), 2).opacity, 1.0);
}

#[test]
fn a_formula_places_a_shape_flying_in() {
    let fly = format!(
        r##"{}<p:anim calcmode="lin" valueType="num">{}<p:tavLst><p:tav tm="0"><p:val><p:strVal val="1+#ppt_h/2"/></p:val></p:tav><p:tav tm="100000"><p:val><p:strVal val="#ppt_y"/></p:val></p:tav></p:tavLst></p:anim>"##,
        visibility(2, "visible", 0),
        behaviour(2, r#"dur="1000""#, "ppt_y")
    );
    let show = main_sequence(&[click(&[(0, fly)])]);
    near(layer(&show.at(&step(1), 0.0), 2).centre.1, 1.1);
    near(layer(&show.at(&step(1), 500.0), 2).centre.1, 0.8);
    near(layer(&show.at(&step(1), 1000.0), 2).centre.1, 0.5);
}

#[test]
fn easing_and_the_time_filter_bend_time() {
    let turn = |common: &str| {
        let spin = format!(
            r#"<p:animRot by="21600000">{}</p:animRot>"#,
            behaviour(2, common, "r")
        );
        main_sequence(&[click(&[(0, spin)])])
    };
    // Half accelerating and half decelerating: the top speed is 2, and a
    // quarter of the time has covered an eighth of the way.
    let eased = turn(r#"dur="1000" accel="50000" decel="50000""#);
    near(layer(&eased.at(&step(1), 250.0), 2).rotation, 45.0);
    let filtered = turn(r#"dur="1000" tmFilter="0,0; .5,1; 1,1""#);
    near(layer(&filtered.at(&step(1), 250.0), 2).rotation, 180.0);
}

#[test]
fn an_exit_wipes_and_then_hides() {
    let exit = format!(
        r#"<p:animEffect transition="out" filter="wipe(down)">{}</p:animEffect>{}"#,
        behaviour(2, r#"dur="500""#, ""),
        visibility(2, "hidden", 499)
    );
    let show = main_sequence(&[click(&[(0, exit)])]);
    assert!(layer(&show.at(&step(0), 0.0), 2).visible);
    let frame = show.at(&step(1), 250.0);
    let clip = layer(&frame, 2).clip.clone().expect("a clip");
    assert_eq!(
        (clip.filter.as_str(), clip.subtype.as_str(), clip.out),
        ("wipe", "down", true)
    );
    near(clip.progress, 0.5);
    assert!(!layer(&show.at(&step(1), 500.0), 2).visible);
}

#[test]
fn a_group_that_waits_for_no_click_starts_with_the_slide() {
    let alone = format!(
        r#"<p:par><p:cTn fill="hold"><p:stCondLst><p:cond delay="indefinite"/><p:cond evt="onBegin" delay="0"><p:tn val="2"/></p:cond></p:stCondLst><p:childTnLst>{}</p:childTnLst></p:cTn></p:par>"#,
        appear_by(2, "fade", 500)
    );
    let show = main_sequence(&[alone]);
    assert_eq!(show.clicks(), 0);
    near(layer(&show.at(&step(0), 250.0), 2).opacity, 0.5);
}

#[test]
fn a_clicked_shape_starts_its_own_sequence() {
    let sequence = format!(
        r#"<p:seq><p:cTn id="9" nodeType="interactiveSeq"><p:stCondLst><p:cond evt="onClick" delay="0"><p:tgtEl><p:spTgt spid="7"/></p:tgtEl></p:cond></p:stCondLst><p:childTnLst>{}</p:childTnLst></p:cTn></p:seq>"#,
        click(&[(0, appear_by(2, "fade", 500))])
    );
    let show = timeline(&sequence);
    assert_eq!(show.triggers(), vec![(7, 1)]);
    assert!(!layer(&show.at(&step(0), 0.0), 2).visible);
    let state = State {
        step: 0,
        fired: vec![Fired {
            sequence: 0,
            clicks: 1,
            ms: 250.0,
        }],
    };
    near(layer(&show.at(&state, 0.0), 2).opacity, 0.5);
}

/// The box round the areas a clip shows.
fn showing(filter: &str, subtype: &str, progress: f64, out: bool) -> [f64; 4] {
    let clip = Clip {
        filter: filter.to_owned(),
        subtype: subtype.to_owned(),
        progress,
        out,
    };
    clip.shown()
        .iter()
        .flatten()
        .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
            [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]
        })
}

#[test]
fn a_wipe_starts_from_the_side_it_names_and_leaves_towards_it() {
    assert_eq!(showing("wipe", "down", 0.25, false), [0.0, 0.75, 1.0, 1.0]);
    assert_eq!(showing("wipe", "left", 0.25, false), [0.0, 0.0, 0.25, 1.0]);
    assert_eq!(showing("wipe", "down", 0.25, true), [0.0, 0.0, 1.0, 0.75]);
    assert_eq!(showing("box", "out", 0.5, false), [0.25, 0.25, 0.75, 0.75]);
}

#[test]
fn a_rewound_effect_returns_the_shape_when_done() {
    let spin = format!(
        r#"<p:animRot by="5400000">{}</p:animRot>"#,
        behaviour(2, r#"dur="1000""#, "r").replace(r#"fill="hold""#, r#"fill="remove""#)
    );
    let show = main_sequence(&[click(&[(0, spin)])]);
    near(layer(&show.at(&step(1), 500.0), 2).rotation, 45.0);
    near(layer(&show.at(&step(1), 1000.0), 2).rotation, 0.0);
}

#[test]
fn letters_and_words_take_their_turn() {
    let effect = |kind: &str| {
        format!(
            r#"<p:par><p:cTn fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst><p:par><p:cTn><p:iterate type="{kind}"><p:tmPct val="50000"/></p:iterate><p:childTnLst>{}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>"#,
            appear_by(2, "fade", 1000)
        )
    };
    let text = r#"<p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr id="2" name="t"/></p:nvSpPr><p:txBody><a:p><a:r><a:t>Go on</a:t></a:r></a:p><a:p><a:r><a:t>now</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld>"#;
    let show = |kind: &str| {
        let sequence = format!(
            r#"<p:seq><p:cTn id="2" nodeType="mainSeq"><p:childTnLst>{}</p:childTnLst></p:cTn></p:seq>"#,
            effect(kind)
        );
        timeline_of(text, &sequence)
    };
    // Three words, half a second apart, each fading for a second.
    let words = show("wd");
    near(words.duration(1), 2000.0);
    let frame = words.at(&step(1), 750.0);
    let parts: Vec<_> = frame
        .layers
        .iter()
        .map(|l| (l.target.part, l.opacity))
        .collect();
    assert_eq!(
        parts,
        vec![
            (TargetPart::Characters(0, 1), 0.75),
            (TargetPart::Characters(3, 4), 0.25),
            // Not yet begun: hidden, and as opaque as the slide draws it.
            (TargetPart::Characters(6, 8), 1.0),
        ]
    );
    assert!(!frame.layers[2].visible);
    assert_eq!(show("lt").at(&step(1), 0.0).layers.len(), 7);
}
