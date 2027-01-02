// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Editing animations, transitions and custom shows: what is written is read
//! back by the show as ECMA-376 Part 1, 19.5 and 19.2.1.7 say it plays.

#![allow(clippy::unwrap_used)]

mod common;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_pptx::{
    CustomShowOp, Deck, DeckKind, EditSession, EffectClass, EffectStart, Fired, ObjectOp, Op, Show,
    ShowStart, ShowState, SlideId, TimingOp, TransitionChange, TransitionKind,
};

const FIRST: SlideId = SlideId(256);
const SECOND: SlideId = SlideId(257);

fn boxed(id: u32) -> String {
    shape(id, "", &format!("{}{RED}", xfrm(10, 10, 100, 50)), "")
}

fn builder(after: &str) -> Builder {
    let shapes = format!("{}{}{}", boxed(2), boxed(3), boxed(4));
    let mut slide = Slide::with(&shapes);
    slide.after = after.to_owned();
    Builder::new(vec![slide, Slide::with(&boxed(2))])
}

fn session() -> EditSession {
    EditSession::new(builder("").open())
}

fn timing(session: &mut EditSession, op: TimingOp) {
    session.apply(Op::Timing { slide: FIRST, op }).unwrap();
}

fn add(session: &mut EditSession, shape: u32, effect: &str, start: EffectStart) {
    timing(
        session,
        TimingOp::AddEffect {
            shape,
            class: EffectClass::Entrance,
            effect: effect.to_owned(),
            option: None,
            start,
            by_paragraph: false,
        },
    );
}

/// The shapes and starts of the slide's effects, in their order.
fn listed(deck: &Deck) -> Vec<(u32, EffectStart)> {
    deck.effects(FIRST)
        .unwrap()
        .iter()
        .map(|e| (e.shape, e.start))
        .collect()
}

fn clicks(session: &mut EditSession) -> usize {
    session.deck_mut().timeline(FIRST).unwrap().clicks()
}

fn visible(session: &mut EditSession, shape: u32, step: usize) -> bool {
    let timeline = session.deck_mut().timeline(FIRST).unwrap();
    let state = ShowState {
        step,
        fired: Vec::new(),
    };
    timeline
        .at(&state, f64::MAX)
        .layers
        .iter()
        .find(|l| l.target.shape == shape)
        .is_none_or(|l| l.visible)
}

use EffectStart::{AfterPrevious, OnClick, WithPrevious};

#[test]
fn added_effects_play_in_their_order() {
    let mut s = session();
    add(&mut s, 2, "appear", OnClick);
    add(&mut s, 3, "fade", OnClick);
    add(&mut s, 4, "flyIn", WithPrevious);
    assert_eq!(
        listed(s.deck()),
        [(2, OnClick), (3, OnClick), (4, WithPrevious)]
    );
    assert_eq!(clicks(&mut s), 2);
    assert!(!visible(&mut s, 2, 0));
    assert!(visible(&mut s, 2, 1));
    assert!(!visible(&mut s, 4, 1));
    assert!(visible(&mut s, 4, 2));
    let found = s.deck().effects(FIRST).unwrap();
    assert_eq!((found[1].preset, found[1].duration), (10, 500.0));
    assert_eq!(found[2].effect.as_deref(), Some("flyIn"));
}

#[test]
fn an_effect_after_previous_waits_for_it() {
    let mut s = session();
    add(&mut s, 2, "fade", OnClick);
    add(&mut s, 3, "fade", AfterPrevious);
    assert_eq!(clicks(&mut s), 1);
    let timeline = s.deck_mut().timeline(FIRST).unwrap();
    assert_eq!(timeline.duration(1), 1000.0);
}

#[test]
fn starts_regroup_the_clicks() {
    let mut s = session();
    add(&mut s, 2, "appear", OnClick);
    add(&mut s, 3, "appear", OnClick);
    add(&mut s, 4, "appear", OnClick);
    timing(
        &mut s,
        TimingOp::SetStart {
            effect: 2,
            start: WithPrevious,
        },
    );
    assert_eq!(clicks(&mut s), 2);
    // The first effect run with the slide needs no click.
    timing(
        &mut s,
        TimingOp::SetStart {
            effect: 0,
            start: AfterPrevious,
        },
    );
    assert_eq!(clicks(&mut s), 1);
    assert!(visible(&mut s, 2, 0));
}

#[test]
fn duration_and_delay_change_what_the_timeline_plays() {
    let mut s = session();
    add(&mut s, 2, "fade", OnClick);
    timing(
        &mut s,
        TimingOp::SetDuration {
            effect: 0,
            ms: 2000.0,
        },
    );
    timing(
        &mut s,
        TimingOp::SetDelay {
            effect: 0,
            ms: 250.0,
        },
    );
    let found = s.deck().effects(FIRST).unwrap();
    assert_eq!((found[0].duration, found[0].delay), (2000.0, 250.0));
    assert_eq!(s.deck_mut().timeline(FIRST).unwrap().duration(1), 2250.0);
}

#[test]
fn an_option_and_a_path_are_written() {
    let mut s = session();
    add(&mut s, 2, "wipe", OnClick);
    timing(
        &mut s,
        TimingOp::SetOption {
            effect: 0,
            option: "left".to_owned(),
        },
    );
    assert_eq!(
        s.deck().effects(FIRST).unwrap()[0].option.as_deref(),
        Some("left")
    );
    timing(
        &mut s,
        TimingOp::AddEffect {
            shape: 3,
            class: EffectClass::Path,
            effect: "custom".to_owned(),
            option: None,
            start: OnClick,
            by_paragraph: false,
        },
    );
    let path = "M 0 0 L 0.5 0 E".to_owned();
    timing(
        &mut s,
        TimingOp::SetPath {
            effect: 1,
            path: path.clone(),
        },
    );
    assert_eq!(s.deck().effects(FIRST).unwrap()[1].path, Some(path));
}

#[test]
fn reordering_effects_keeps_unknown_nodes() {
    let own = "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" nodeType=\"tmRoot\"><p:childTnLst>\
        <p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\" own=\"kept\"><p:childTnLst>\
        <p:par><p:cTn id=\"3\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst>\
        <p:par><p:cTn id=\"4\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
        <p:par><p:cTn id=\"5\" presetID=\"1\" presetClass=\"entr\" presetSubtype=\"0\" nodeType=\"clickEffect\" fill=\"hold\"><p:childTnLst>\
        <p:set><p:cBhvr><p:cTn id=\"6\" dur=\"1\"/><p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl></p:cBhvr></p:set><p:mystery/></p:childTnLst></p:cTn></p:par>\
        </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>\
        <p:par><p:cTn id=\"7\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst>\
        <p:par><p:cTn id=\"8\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
        <p:par><p:cTn id=\"9\" presetID=\"1\" presetClass=\"entr\" presetSubtype=\"0\" nodeType=\"clickEffect\" fill=\"hold\"><p:childTnLst>\
        <p:set><p:cBhvr><p:cTn id=\"10\" dur=\"1\"/><p:tgtEl><p:spTgt spid=\"3\"/></p:tgtEl></p:cBhvr></p:set></p:childTnLst></p:cTn></p:par>\
        </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>\
        </p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>";
    let mut s = EditSession::new(builder(own).open());
    timing(&mut s, TimingOp::ReorderEffect { effect: 0, to: 1 });
    assert_eq!(listed(s.deck()), [(3, OnClick), (2, OnClick)]);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("out.pptx");
    s.save_copy(&path, false, &[]).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("ppt/slides/slide1.xml").unwrap(), &mut xml)
        .unwrap();
    assert!(xml.contains("own=\"kept\""));
    assert!(xml.contains("<p:mystery/>"));
}

#[test]
fn removing_the_last_effect_leaves_no_timing() {
    let mut s = session();
    add(&mut s, 2, "fade", OnClick);
    timing(&mut s, TimingOp::RemoveEffect { effect: 0 });
    assert!(listed(s.deck()).is_empty());
    assert_eq!(clicks(&mut s), 0);
}

#[test]
fn deleting_a_shape_removes_its_effects() {
    let mut s = session();
    add(&mut s, 2, "fade", OnClick);
    add(&mut s, 3, "fade", OnClick);
    s.apply(Op::Object {
        slide: FIRST,
        op: ObjectOp::Delete { shapes: vec![2] },
    })
    .unwrap();
    assert_eq!(listed(s.deck()), [(3, OnClick)]);
}

#[test]
fn the_painter_copies_a_shapes_effects() {
    let mut s = session();
    add(&mut s, 2, "fade", OnClick);
    timing(
        &mut s,
        TimingOp::Paint {
            from: 2,
            to: vec![4],
        },
    );
    assert_eq!(listed(s.deck()), [(2, OnClick), (4, OnClick)]);
    assert!(!visible(&mut s, 4, 1));
    assert!(visible(&mut s, 4, 2));
}

#[test]
fn a_new_transition_with_no_duration_named_still_plays() {
    let mut s = session();
    let change = TransitionChange {
        kind: Some("fade".to_owned()),
        ..TransitionChange::default()
    };
    timing(&mut s, TimingOp::SetTransition { change });
    // `spd` is `fast` where it is not written (19.3.1.50), 500 ms here.
    assert_eq!(s.deck().transition(FIRST).unwrap().duration, 500.0);
    // A duration the user asks for is kept, none at all among them.
    let change = TransitionChange {
        duration: Some(0.0),
        ..TransitionChange::default()
    };
    timing(&mut s, TimingOp::SetTransition { change });
    assert_eq!(s.deck().transition(FIRST).unwrap().duration, 0.0);
}

#[test]
fn a_transition_is_set_and_applied_to_all() {
    let mut s = session();
    let change = TransitionChange {
        kind: Some("push".to_owned()),
        duration: Some(1500.0),
        direction: Some("l".to_owned()),
        on_click: Some(false),
        after: Some(Some(3000.0)),
    };
    timing(&mut s, TimingOp::SetTransition { change });
    let found = s.deck().transition(FIRST).unwrap();
    assert_eq!(found.kind, TransitionKind::Push);
    assert_eq!(
        (found.duration, found.on_click, found.after),
        (1500.0, false, Some(3000.0))
    );
    assert_eq!(found.direction, "l");
    timing(&mut s, TimingOp::ApplyToAll);
    assert_eq!(s.deck().transition(SECOND).unwrap(), found);
}

#[test]
fn a_custom_show_is_made_and_played() {
    let mut s = session();
    s.apply(Op::CustomShow(CustomShowOp::Add {
        name: "Short".to_owned(),
        slides: vec![SECOND],
    }))
    .unwrap();
    let shows = s.deck().custom_shows();
    assert_eq!((shows.len(), shows[0].name.as_str()), (1, "Short"));
    assert_eq!(shows[0].slides, [SECOND]);
    let start = ShowStart {
        custom: Some(shows[0].id),
        ..ShowStart::default()
    };
    let (show, _) = Show::start(s.deck_mut(), start).unwrap();
    assert_eq!(show.slide(), Some(SECOND));
}

#[test]
fn rehearsed_timings_move_the_show_on() {
    let mut s = session();
    s.apply(Op::Rehearsed {
        timings: vec![(FIRST, 4000.0)],
    })
    .unwrap();
    let (show, _) = Show::start(s.deck_mut(), ShowStart::default()).unwrap();
    assert_eq!(show.advance_after(s.deck()).unwrap(), Some(4000.0));
}

#[test]
fn undoing_timing_edits_saves_the_first_slide_as_it_was() {
    let mut s = session();
    let folder = tempfile::tempdir().unwrap();
    let read = |s: &mut EditSession, name: &str| {
        let path = folder.path().join(name);
        s.save_copy(&path, false, &[]).unwrap();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut xml = Vec::new();
        for part in ["ppt/slides/slide1.xml", "ppt/presentation.xml"] {
            std::io::Read::read_to_end(&mut zip.by_name(part).unwrap(), &mut xml).unwrap();
        }
        xml
    };
    let first = read(&mut s, "first.pptx");
    add(&mut s, 2, "fade", OnClick);
    timing(
        &mut s,
        TimingOp::SetTransition {
            change: TransitionChange {
                kind: Some("fade".to_owned()),
                ..TransitionChange::default()
            },
        },
    );
    s.apply(Op::CustomShow(CustomShowOp::Add {
        name: "x".to_owned(),
        slides: vec![FIRST],
    }))
    .unwrap();
    while s.undo().is_some() {}
    assert_eq!(read(&mut s, "after.pptx"), first);
}

fn written(session: &EditSession) -> String {
    session
        .changed_parts()
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect()
}

#[test]
fn the_other_filter_effects_are_written_and_read_back() {
    let mut s = session();
    let effects = [
        ("blinds", Some("vertical"), "blinds(vertical)"),
        ("box", None, "box(in)"),
        ("checkerboard", None, "checkerboard(across)"),
        ("diamond", Some("out"), "diamond(out)"),
        ("dissolve", None, "dissolve"),
        ("plus", None, "plus(in)"),
        ("strips", Some("rightUp"), "strips(upRight)"),
        ("wedge", None, "wedge"),
    ];
    for (name, option, _) in effects {
        timing(
            &mut s,
            TimingOp::AddEffect {
                shape: 2,
                class: EffectClass::Entrance,
                effect: name.to_owned(),
                option: option.map(str::to_owned),
                start: OnClick,
                by_paragraph: false,
            },
        );
    }
    add(&mut s, 3, "floatUp", OnClick);
    add(&mut s, 4, "floatDown", OnClick);
    let xml = written(&s);
    for (name, _, filter) in effects {
        assert!(
            xml.contains(&format!("filter=\"{filter}\"")),
            "{name}: {xml}"
        );
    }
    let listed: Vec<Option<String>> = s
        .deck()
        .effects(FIRST)
        .unwrap()
        .into_iter()
        .map(|e| e.effect)
        .collect();
    let names: Vec<&str> = effects
        .iter()
        .map(|e| e.0)
        .chain(["floatUp", "floatDown"])
        .collect();
    assert_eq!(
        listed
            .iter()
            .map(|n| n.as_deref().unwrap())
            .collect::<Vec<_>>(),
        names
    );
    assert!(!visible(&mut s, 3, 0));
    assert!(visible(&mut s, 3, 9));
}

#[test]
fn an_effect_is_given_a_trigger_and_taken_back() {
    let mut s = session();
    add(&mut s, 2, "appear", OnClick);
    add(&mut s, 3, "appear", OnClick);
    timing(
        &mut s,
        TimingOp::SetTrigger {
            effect: 1,
            trigger: Some(4),
        },
    );
    let effects = s.deck().effects(FIRST).unwrap();
    assert_eq!(
        effects
            .iter()
            .map(|e| (e.shape, e.trigger))
            .collect::<Vec<_>>(),
        [(2, None), (3, Some(4))]
    );
    let xml = written(&s);
    assert!(xml.contains("nodeType=\"interactiveSeq\""), "{xml}");
    assert!(!xml.contains("<p:childTnLst/>"), "{xml}");
    assert_eq!(clicks(&mut s), 1);
    // Clicking through the slide leaves it hidden; clicking shape 4 shows it.
    assert!(!visible(&mut s, 3, 1));
    let timeline = s.deck_mut().timeline(FIRST).unwrap();
    let fired = ShowState {
        step: 0,
        fired: vec![Fired {
            sequence: 0,
            clicks: 1,
            ms: f64::MAX,
        }],
    };
    let shown = timeline.at(&fired, f64::MAX);
    assert!(shown
        .layers
        .iter()
        .filter(|l| l.target.shape == 3)
        .all(|l| l.visible));

    timing(
        &mut s,
        TimingOp::SetTrigger {
            effect: 1,
            trigger: None,
        },
    );
    assert_eq!(listed(s.deck()), [(2, OnClick), (3, OnClick)]);
    let xml = written(&s);
    assert!(!xml.contains("interactiveSeq"), "{xml}");
    assert!(!xml.contains("<p:childTnLst/>"), "{xml}");
    assert!(s
        .apply(Op::Timing {
            slide: FIRST,
            op: TimingOp::SetTrigger {
                effect: 0,
                trigger: Some(99),
            },
        })
        .is_err());
}

#[test]
fn removing_one_of_two_effects_leaves_no_empty_group() {
    let mut s = session();
    add(&mut s, 2, "appear", OnClick);
    add(&mut s, 3, "appear", OnClick);
    timing(&mut s, TimingOp::RemoveEffect { effect: 0 });
    let xml = written(&s);
    assert!(!xml.contains("<p:childTnLst/>"), "{xml}");
    assert_eq!(clicks(&mut s), 1);
}

#[test]
fn text_is_animated_by_paragraph() {
    let text = "<p:txBody><a:bodyPr/><a:p><a:r><a:t>one</a:t></a:r></a:p><a:p/>\
                <a:p><a:r><a:t>two</a:t></a:r></a:p></p:txBody></p:sp>";
    let words = boxed(2).replace("</p:spPr></p:sp>", &format!("</p:spPr>{text}"));
    let mut s = EditSession::new(Builder::new(vec![Slide::with(&words)]).open());
    timing(
        &mut s,
        TimingOp::AddEffect {
            shape: 2,
            class: EffectClass::Entrance,
            effect: "fade".to_owned(),
            option: None,
            start: OnClick,
            by_paragraph: true,
        },
    );
    let effects = s.deck().effects(FIRST).unwrap();
    assert_eq!(
        effects.iter().map(|e| e.paragraphs).collect::<Vec<_>>(),
        [Some((0, 0)), Some((2, 2))]
    );
    assert_eq!(clicks(&mut s), 2);
    let xml = written(&s);
    assert!(xml.contains("build=\"p\""), "{xml}");
    timing(
        &mut s,
        TimingOp::SetOption {
            effect: 0,
            option: String::new(),
        },
    );
    assert_eq!(s.deck().effects(FIRST).unwrap()[0].paragraphs, Some((0, 0)));
}

#[test]
fn an_edit_of_a_timing_held_twice_is_made_to_both_forms() {
    let shape = shape(2, "", &format!("{}{RED}", xfrm(10, 10, 100, 100)), "");
    let timing = "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" nodeType=\"tmRoot\"/></p:par></p:tnLst></p:timing>";
    let mut slide = Slide::with(&shape);
    slide.after = format!(
        "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
         <mc:Choice xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" Requires=\"p14\">{timing}</mc:Choice>\
         <mc:Fallback>{timing}</mc:Fallback></mc:AlternateContent>"
    );
    let mut edit = EditSession::new(Builder::new(vec![slide]).open());
    let id = edit.deck().slides().next().unwrap().id;
    let add = TimingOp::AddEffect {
        shape: 2,
        class: EffectClass::Entrance,
        effect: "fade".to_owned(),
        option: None,
        start: EffectStart::OnClick,
        by_paragraph: false,
    };
    edit.apply(Op::Timing { slide: id, op: add }).unwrap();
    assert_eq!(edit.deck().effects(id).unwrap().len(), 1);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("twice.pptx");
    edit.save_as(&path, DeckKind::Pptx, false, &[]).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let mut written = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("ppt/slides/slide1.xml").unwrap(),
        &mut written,
    )
    .unwrap();
    assert_eq!(written.matches("<p:timing>").count(), 2, "{written}");
    assert_eq!(written.matches("spid=\"2\"").count() % 2, 0, "{written}");
    assert_eq!(
        written.matches("presetClass=\"entr\"").count(),
        2,
        "{written}"
    );
    edit.apply(Op::Timing {
        slide: id,
        op: TimingOp::RemoveEffect { effect: 0 },
    })
    .unwrap();
    assert!(edit.deck().effects(id).unwrap().is_empty());
}

#[test]
fn the_painter_leaves_effects_on_words_the_shape_does_not_have() {
    let words = |id, text: &str| {
        let body = format!("<p:txBody><a:bodyPr/>{text}</p:txBody></p:sp>");
        boxed(id).replace("</p:spPr></p:sp>", &format!("</p:spPr>{body}"))
    };
    let line = "<a:p><a:r><a:t>line</a:t></a:r></a:p>";
    let shapes = format!(
        "{}{}{}",
        words(2, &line.repeat(2)),
        words(3, line),
        boxed(4)
    );
    let mut s = EditSession::new(Builder::new(vec![Slide::with(&shapes)]).open());
    timing(
        &mut s,
        TimingOp::AddEffect {
            shape: 2,
            class: EffectClass::Entrance,
            effect: "fade".to_owned(),
            option: None,
            start: OnClick,
            by_paragraph: true,
        },
    );
    timing(
        &mut s,
        TimingOp::Paint {
            from: 2,
            to: vec![3, 4],
        },
    );
    let effects = s.deck().effects(FIRST).unwrap();
    let on: Vec<_> = effects.iter().map(|e| (e.shape, e.paragraphs)).collect();
    assert_eq!(
        on,
        [(2, Some((0, 0))), (2, Some((1, 1))), (3, Some((0, 0)))]
    );
}
