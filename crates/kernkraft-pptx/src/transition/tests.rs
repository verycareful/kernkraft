// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! Kinds, options and defaults follow ECMA-376 Part 1, 19.5.

#![allow(clippy::expect_used)]

use kernkraft_opc::{Limits, PartName};

use super::{read, Piece, Side, Transition, TransitionKind, NAMES};
use crate::xml;

fn slide(inside: &str) -> Transition {
    let text = format!(
        r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">{inside}</p:sld>"#
    );
    let part = PartName::new("/ppt/slides/slide1.xml").expect("a part name");
    read(&xml::parse(&part, text.as_bytes(), &Limits::default()).expect("the XML"))
}

fn lasting(kind: TransitionKind, direction: &str) -> Transition {
    Transition {
        kind,
        duration: 1000.0,
        direction: direction.to_owned(),
        ..Transition::default()
    }
}

/// The box a piece is drawn in: left, top, right, bottom.
fn bounds(piece: &Piece) -> [f64; 4] {
    piece
        .vertices
        .iter()
        .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, v| {
            [
                b[0].min(v.at.0),
                b[1].min(v.at.1),
                b[2].max(v.at.0),
                b[3].max(v.at.1),
            ]
        })
}

fn close(found: [f64; 4], expected: [f64; 4]) {
    assert!(
        found
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 1e-9),
        "{found:?} is not {expected:?}"
    );
}

#[test]
fn the_newer_choice_is_read_with_its_duration() {
    let found = slide(
        r#"<mc:AlternateContent><mc:Choice Requires="p14"><p:transition spd="slow" p14:dur="1600" advClick="0" advTm="3000"><p14:prism isContent="1" dir="u"/></p:transition></mc:Choice><mc:Fallback><p:transition spd="slow"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>"#,
    );
    assert_eq!(found.kind, TransitionKind::Prism);
    assert_eq!(
        (found.duration, found.on_click, found.after),
        (1600.0, false, Some(3000.0))
    );
    assert_eq!((found.direction.as_str(), found.content_only), ("u", true));
    let plain = slide(r#"<p:transition><p:wheel spokes="8"/></p:transition>"#);
    assert_eq!(
        (plain.duration, plain.spokes, plain.on_click),
        (500.0, 8, true)
    );
    assert_eq!(slide("").kind, TransitionKind::None);
}

#[test]
fn an_unknown_transition_is_a_cut() {
    let found = slide(r#"<p:transition><p:teleport/></p:transition>"#);
    assert_eq!(found.kind, TransitionKind::Unknown);
    let frame = found.at(1.0);
    assert_eq!(frame.pieces.len(), 1);
    assert_eq!(frame.pieces[0].side, Side::To);
}

#[test]
fn a_push_carries_both_slides() {
    let frame = lasting(TransitionKind::Push, "").at(250.0);
    close(bounds(&frame.pieces[0]), [-0.25, 0.0, 0.75, 1.0]);
    close(bounds(&frame.pieces[1]), [0.75, 0.0, 1.75, 1.0]);
}

#[test]
fn a_wipe_uncovers_in_its_direction() {
    let frame = lasting(TransitionKind::Wipe, "d").at(250.0);
    assert_eq!(frame.pieces[1].side, Side::To);
    close(bounds(&frame.pieces[1]), [0.0, 0.0, 1.0, 0.25]);
}

#[test]
fn a_fade_through_black_shows_one_slide_at_a_time() {
    let mut fade = lasting(TransitionKind::Fade, "");
    fade.through_black = true;
    let frame = fade.at(250.0);
    assert_eq!(frame.pieces.len(), 1);
    assert_eq!(
        (frame.pieces[0].side, frame.pieces[0].opacity),
        (Side::From, 0.5)
    );
}

#[test]
fn a_box_opens_from_the_middle_or_closes_onto_it() {
    let out = lasting(TransitionKind::Zoom, "").at(250.0);
    assert_eq!(
        (out.pieces[0].side, out.pieces[1].side),
        (Side::From, Side::To)
    );
    close(bounds(&out.pieces[1]), [0.375, 0.375, 0.625, 0.625]);
    let inward = lasting(TransitionKind::Zoom, "in").at(250.0);
    assert_eq!(
        (inward.pieces[0].side, inward.pieces[1].side),
        (Side::To, Side::From)
    );
    close(bounds(&inward.pieces[1]), [0.125, 0.125, 0.875, 0.875]);
    // The picture stays where it is: only the box moves.
    for vertex in &inward.pieces[1].vertices {
        assert_eq!(vertex.source, vertex.at);
    }
}

#[test]
fn a_smooth_reveal_passes_through_white() {
    let reveal = lasting(TransitionKind::Reveal, "");
    for (ms, side, veil) in [(250.0, Side::From, 0.5), (750.0, Side::To, 0.5)] {
        let frame = reveal.at(ms);
        assert_eq!((frame.pieces[0].side, frame.pieces[0].opacity), (side, 1.0));
        assert!((frame.flash - veil).abs() < 1e-9, "{}", frame.flash);
    }
    let mut black = lasting(TransitionKind::Reveal, "");
    black.through_black = true;
    let frame = black.at(250.0);
    assert_eq!((frame.pieces[0].opacity, frame.flash), (0.5, 0.0));
}

#[test]
fn every_kind_starts_on_the_old_slide_and_ends_on_the_new() {
    let whole = |side| {
        let mut shown = lasting(TransitionKind::None, "").at(0.0).pieces[0].clone();
        shown.side = side;
        vec![shown]
    };
    for (name, kind) in NAMES {
        for direction in ["", "l", "r", "u", "d", "lu", "rd", "in", "out", "vert"] {
            let transition = lasting(kind, direction);
            assert_eq!(transition.at(0.0).pieces, whole(Side::From), "{name}");
            assert_eq!(transition.at(1000.0).pieces, whole(Side::To), "{name}");
            for ms in [1.0, 199.0, 500.0, 999.0] {
                for piece in transition.at(ms).pieces {
                    assert!((0.0..=1.0).contains(&piece.opacity), "{name} {ms}");
                    assert!(
                        piece.vertices.iter().all(|v| {
                            v.at.0.is_finite()
                                && v.at.1.is_finite()
                                && (-1e-9..=1.0 + 1e-9).contains(&v.source.0)
                                && (-1e-9..=1.0 + 1e-9).contains(&v.source.1)
                        }),
                        "{name} {direction} {ms}"
                    );
                }
            }
        }
    }
}
