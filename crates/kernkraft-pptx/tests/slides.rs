// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Slides added, copied, removed, moved and changed.

#![allow(clippy::unwrap_used)]

mod common;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_pptx::{
    EditSession, LinkTarget, Look, NewFill, Op, RunStyle, SlideId, SlideOp, TextPosition,
    TextRange, TextTarget,
};

const FIRST: SlideId = SlideId(256);
const SECOND: SlideId = SlideId(257);
const THIRD: SlideId = SlideId(258);

const TITLE: &str = "<p:ph type=\"title\"/>";
const BODY: &str = "<p:ph idx=\"1\"/>";

fn builder(slides: &[&str]) -> Builder {
    let mut builder = Builder::new(
        slides
            .iter()
            .map(|t| Slide::with(&shape(2, TITLE, "", t)))
            .collect(),
    );
    builder.layout = shape(2, TITLE, &xfrm(10, 10, 600, 50), "")
        + &shape(3, BODY, &xfrm(10, 100, 600, 300), "")
        + &shape(
            4,
            "<p:ph type=\"dt\" idx=\"10\"/>",
            &xfrm(10, 500, 100, 20),
            "",
        );
    builder.more_layouts = vec![(
        "Plain".to_owned(),
        shape(2, TITLE, &xfrm(20, 20, 500, 40), ""),
    )];
    builder
}

fn session(slides: &[&str]) -> EditSession {
    EditSession::new(builder(slides).open())
}

fn apply(edit: &mut EditSession, op: SlideOp) -> kernkraft_pptx::Changed {
    edit.apply(Op::Slides(op)).unwrap()
}

fn names(edit: &EditSession) -> Vec<String> {
    edit.deck().slides().map(|s| s.name.clone()).collect()
}

fn ids(edit: &EditSession) -> Vec<u32> {
    edit.deck().slides().map(|s| s.id.0).collect()
}

fn layout(edit: &EditSession, at: usize) -> String {
    edit.deck().layouts().unwrap()[at].id.clone()
}

fn typing(edit: &mut EditSession, slide: SlideId, shape: u32, text: &str) {
    let target = TextTarget {
        slide,
        shape,
        cell: None,
    };
    let at = TextPosition {
        paragraph: 0,
        offset: 0,
    };
    edit.apply(Op::InsertText {
        range: TextRange::caret(target, at),
        text: text.to_owned(),
        style: RunStyle::default(),
    })
    .unwrap();
}

#[test]
fn a_new_slide_has_the_placeholders_of_its_layout_and_no_date() {
    let mut edit = session(&["one"]);
    let first = layout(&edit, 0);
    let changed = apply(
        &mut edit,
        SlideOp::Add {
            at: 1,
            layout: first,
        },
    );
    assert!(changed.structure);
    assert_eq!(ids(&edit), [256, 257]);
    typing(&mut edit, SECOND, 2, "new");
    typing(&mut edit, SECOND, 3, "body");
    assert_eq!(names(&edit), ["one", "new"]);
    // The date placeholder is not copied: only the title and the body are.
    assert_eq!(edit.deck_mut().layers(SECOND).unwrap().texts.len(), 2);
    for _ in 0..3 {
        edit.undo().unwrap();
    }
    assert_eq!(ids(&edit), [256]);
    edit.redo().unwrap();
    assert_eq!(ids(&edit), [256, 257]);
}

#[test]
fn a_duplicate_follows_its_slide_and_changes_alone() {
    let mut edit = session(&["one", "two"]);
    apply(
        &mut edit,
        SlideOp::Duplicate {
            slides: vec![FIRST],
        },
    );
    assert_eq!(ids(&edit), [256, 258, 257]);
    typing(&mut edit, THIRD, 2, "copy of ");
    assert_eq!(names(&edit), ["one", "copy of one", "two"]);
}

#[test]
fn deleting_a_slide_takes_the_links_to_it() {
    let mut edit = session(&["one", "two"]);
    let target = TextTarget {
        slide: FIRST,
        shape: 2,
        cell: None,
    };
    let at = |offset| TextPosition {
        paragraph: 0,
        offset,
    };
    edit.apply(Op::SetLink {
        range: TextRange {
            target,
            from: at(0),
            to: at(3),
        },
        link: Some(LinkTarget::Slide(SECOND)),
    })
    .unwrap();
    apply(
        &mut edit,
        SlideOp::Delete {
            slides: vec![SECOND],
        },
    );
    assert_eq!(ids(&edit), [256]);
    let first: String = edit
        .changed_parts()
        .filter(|(name, _)| name.as_str() == "/ppt/slides/slide1.xml")
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect();
    assert!(!first.contains("hlinkClick"), "{first}");
    edit.undo().unwrap();
    assert_eq!(ids(&edit), [256, 257]);
}

#[test]
fn moved_and_hidden_slides_say_so() {
    let mut edit = session(&["one", "two", "three"]);
    apply(
        &mut edit,
        SlideOp::Move {
            slides: vec![FIRST, SECOND],
            to: 1,
        },
    );
    assert_eq!(names(&edit), ["three", "one", "two"]);
    apply(
        &mut edit,
        SlideOp::Hide {
            slides: vec![THIRD],
            hidden: true,
        },
    );
    let hidden = |edit: &EditSession| edit.deck().slides().map(|s| s.hidden).collect::<Vec<_>>();
    assert_eq!(hidden(&edit), [true, false, false]);
    edit.undo().unwrap();
    assert_eq!(hidden(&edit), [false; 3]);
    edit.undo().unwrap();
    assert_eq!(names(&edit), ["one", "two", "three"]);
}

#[test]
fn a_changed_layout_keeps_the_text_of_what_it_has_no_place_for() {
    let mut edit = session(&["one"]);
    let first = layout(&edit, 0);
    apply(
        &mut edit,
        SlideOp::Add {
            at: 1,
            layout: first,
        },
    );
    typing(&mut edit, SECOND, 3, "kept");
    let plain = layout(&edit, 1);
    apply(
        &mut edit,
        SlideOp::ChangeLayout {
            slides: vec![SECOND],
            layout: plain,
        },
    );
    // The body has nowhere to go and stays where it was, at (10, 100).
    let slide: String = edit
        .changed_parts()
        .filter(|(name, _)| name.as_str() == "/ppt/slides/slide2.xml")
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect();
    assert!(slide.contains(">kept<"), "{slide}");
    assert!(
        slide.contains("<a:off x=\"127000\" y=\"1270000\"/>"),
        "{slide}"
    );
}

#[test]
fn reset_takes_the_own_place_and_look_away() {
    let own = xfrm(300, 300, 100, 100) + RED;
    let mut builder = builder(&[]);
    builder.slides = vec![Slide::with(&shape(2, TITLE, &own, "one"))];
    let mut edit = EditSession::new(builder.open());
    apply(
        &mut edit,
        SlideOp::Reset {
            slides: vec![FIRST],
        },
    );
    let slide: String = edit
        .changed_parts()
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect();
    assert!(
        !slide.contains("a:xfrm") && !slide.contains("FF0000"),
        "{slide}"
    );
    assert!(slide.contains(">one<"));
}

#[test]
fn a_new_size_keeps_objects_in_proportion_and_centred() {
    // 720 by 540 to 1440 by 540: scale 1, shifted 360 to the right.
    let mut builder = builder(&[]);
    builder.slides = vec![Slide::with(&shape(2, "", &xfrm(10, 20, 100, 50), ""))];
    let mut edit = EditSession::new(builder.open());
    apply(
        &mut edit,
        SlideOp::SetSize {
            width: 1440.0,
            height: 540.0,
            scale: true,
        },
    );
    assert_eq!(edit.deck().size(), (1440.0, 540.0));
    let slide: String = edit
        .changed_parts()
        .filter(|(name, _)| name.as_str() == "/ppt/slides/slide1.xml")
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect();
    assert!(
        slide.contains(&format!(
            "<a:off x=\"{}\" y=\"{}\"/>",
            370 * 12700,
            20 * 12700
        )),
        "{slide}"
    );
    edit.undo().unwrap();
    assert_eq!(edit.deck().size(), (720.0, 540.0));
}

#[test]
fn background_and_notes_are_set_and_undone() {
    let mut edit = session(&["one"]);
    apply(
        &mut edit,
        SlideOp::SetBackground {
            slides: vec![FIRST],
            fill: Some(NewFill::None),
        },
    );
    let slide: String = edit
        .changed_parts()
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect();
    assert!(slide.contains("<p:bg><p:bgPr><a:noFill/>"), "{slide}");
    assert_eq!(edit.deck().notes(FIRST).unwrap(), "");
    apply(
        &mut edit,
        SlideOp::SetNotes {
            slide: FIRST,
            text: "say <this>\nthen that".to_owned(),
        },
    );
    assert_eq!(edit.deck().notes(FIRST).unwrap(), "say <this>\nthen that");
    apply(
        &mut edit,
        SlideOp::SetNotes {
            slide: FIRST,
            text: "other".to_owned(),
        },
    );
    assert_eq!(edit.deck().notes(FIRST).unwrap(), "other");
    edit.undo().unwrap();
    assert_eq!(edit.deck().notes(FIRST).unwrap(), "say <this>\nthen that");
    edit.undo().unwrap();
    assert_eq!(edit.deck().notes(FIRST).unwrap(), "");
}

#[test]
fn sections_start_at_a_slide_and_moved_slides_join_the_one_they_land_in() {
    let mut edit = session(&["one", "two", "three"]);
    apply(
        &mut edit,
        SlideOp::SetSection {
            at: SECOND,
            name: Some("Later".to_owned()),
        },
    );
    let sections = |edit: &EditSession| {
        edit.deck()
            .sections()
            .iter()
            .map(|s| {
                (
                    s.name.clone(),
                    s.slides.iter().map(|i| i.0).collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>()
    };
    let named = |name: &str, slides: &[u32]| (name.to_owned(), slides.to_vec());
    assert_eq!(
        sections(&edit),
        [
            named("Default Section", &[256]),
            named("Later", &[257, 258])
        ]
    );
    apply(
        &mut edit,
        SlideOp::Move {
            slides: vec![FIRST],
            to: 2,
        },
    );
    assert_eq!(
        sections(&edit),
        [
            named("Default Section", &[]),
            named("Later", &[257, 258, 256])
        ]
    );
    apply(
        &mut edit,
        SlideOp::Delete {
            slides: vec![THIRD],
        },
    );
    assert_eq!(
        sections(&edit),
        [named("Default Section", &[]), named("Later", &[257, 256])]
    );
    apply(
        &mut edit,
        SlideOp::SetSection {
            at: SECOND,
            name: None,
        },
    );
    assert_eq!(sections(&edit), [named("Default Section", &[257, 256])]);
}

/// A deck whose master holds a shape of its own, with notes on its slide.
fn foreign() -> EditSession {
    let mut builder = builder(&["alien"]);
    builder.master = shape(9, "", &xfrm(1, 1, 10, 10), "mark");
    let mut edit = EditSession::new(builder.open());
    apply(
        &mut edit,
        SlideOp::SetNotes {
            slide: FIRST,
            text: "told".to_owned(),
        },
    );
    edit
}

fn masters(edit: &EditSession) -> usize {
    edit.deck().layouts().unwrap().len() / 2
}

#[test]
fn a_pasted_slide_takes_the_look_of_the_deck_it_lands_in() {
    let data = foreign().copy_slides(&[FIRST]).unwrap();
    let mut edit = session(&["one"]);
    let changed = apply(
        &mut edit,
        SlideOp::Paste {
            at: 0,
            data,
            look: Look::Target,
        },
    );
    assert_eq!(changed.slides, [SECOND]);
    assert_eq!(names(&edit), ["alien", "one"]);
    assert_eq!(masters(&edit), 1);
    assert_eq!(edit.deck().notes(SECOND).unwrap(), "told");
    edit.deck_mut().layers(SECOND).unwrap();
    edit.undo().unwrap();
    assert_eq!(names(&edit), ["one"]);
}

#[test]
fn a_pasted_slide_that_keeps_its_look_brings_its_master_once() {
    let data = foreign().copy_slides(&[FIRST]).unwrap();
    let mut edit = session(&["one"]);
    for _ in 0..2 {
        apply(
            &mut edit,
            SlideOp::Paste {
                at: 1,
                data: data.clone(),
                look: Look::Source,
            },
        );
    }
    assert_eq!(names(&edit), ["one", "alien", "alien"]);
    assert_eq!(masters(&edit), 2);
    let drawn = edit.deck_mut().layers(THIRD).unwrap();
    assert!(!drawn.texts.is_empty());
    let presentation: String = edit
        .changed_parts()
        .filter(|(name, _)| name.as_str() == "/ppt/presentation.xml")
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect();
    assert!(presentation.contains("id=\"2147483649\""), "{presentation}");
    assert_eq!(edit.deck().problems(), []);
}

#[test]
fn copying_within_a_deck_reuses_its_master() {
    let mut edit = session(&["one", "two"]);
    let data = edit.copy_slides(&[FIRST, SECOND]).unwrap();
    apply(
        &mut edit,
        SlideOp::Paste {
            at: 2,
            data,
            look: Look::Source,
        },
    );
    assert_eq!(names(&edit), ["one", "two", "one", "two"]);
    assert_eq!(masters(&edit), 1);
}

#[test]
fn a_slide_naming_a_part_that_is_not_there_still_copies() {
    let mut builder = builder(&["one"]);
    builder.slides[0].rels = vec![("rId9".to_owned(), "image".to_owned(), "NULL".to_owned())];
    let mut edit = EditSession::new(builder.open());
    apply(
        &mut edit,
        SlideOp::Duplicate {
            slides: vec![FIRST],
        },
    );
    let data = edit.copy_slides(&[FIRST]).unwrap();
    apply(
        &mut edit,
        SlideOp::Paste {
            at: 2,
            data,
            look: Look::Source,
        },
    );
    assert_eq!(names(&edit), ["one", "one", "one"]);
}
