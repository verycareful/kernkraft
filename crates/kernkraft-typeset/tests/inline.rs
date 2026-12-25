// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Boxes set in a line as if they were characters.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kernkraft_font::FontList;
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::frame::{Autofit, Frame};
use kernkraft_typeset::paragraph::{
    layout, Caps, FontSpec, Inline, InlinePart, Paragraph, ParagraphStyle, Run, OBJECT,
};

const SIZE: f64 = 20.0;

fn run(text: &str, inline: Option<Inline>) -> Run {
    Run {
        text: text.to_owned(),
        font: FontSpec {
            family: "Calibri".to_owned(),
            bold: false,
            italic: false,
        },
        size: SIZE,
        spacing: 0.0,
        baseline: 0.0,
        caps: Caps::None,
        language: None,
        kern: true,
        inline,
    }
}

fn part(width: f64, ascent: f64, descent: f64) -> InlinePart {
    InlinePart {
        width,
        ascent,
        descent,
        ..InlinePart::default()
    }
}

fn object(parts: Vec<InlinePart>) -> Run {
    run(&OBJECT.to_string(), Some(Inline { size: SIZE, parts }))
}

fn set(runs: Vec<Run>, width: f64, autofit: Autofit) -> kernkraft_typeset::line::TextLayout {
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let frame = Frame {
        autofit,
        ..Frame::new(width, 1000.0)
    };
    let paragraph = Paragraph {
        runs,
        style: ParagraphStyle::default(),
    };
    layout(&[paragraph], &frame, &fonts).unwrap()
}

#[test]
fn a_tall_box_makes_room_in_its_line() {
    let plain = set(vec![run("ab", None)], 500.0, Autofit::None);
    let laid = set(
        vec![
            run("a", None),
            object(vec![part(50.0, 80.0, 30.0)]),
            run("b", None),
        ],
        500.0,
        Autofit::None,
    );
    let [held] = &laid.objects[..] else {
        panic!("{:?}", laid.objects);
    };
    let line = &laid.lines[0];
    assert_eq!(laid.lines.len(), 1);
    assert!((held.y - line.baseline).abs() < 1e-9);
    assert!(line.baseline - line.rect.y >= 80.0);
    assert!(line.rect.y + line.rect.height - line.baseline >= 30.0);
    assert!(plain.lines[0].rect.height < 80.0);
    // The letter after the box stands past its width.
    let [first, last] = &laid.glyphs[..] else {
        panic!("{:?}", laid.glyphs);
    };
    assert!((held.x + 50.0 - last.x).abs() < 1e-9 && held.x > first.x);
    // The box is one character of the paragraph's text.
    assert_eq!(laid.texts[0], format!("a{OBJECT}b"));
    assert_eq!(line.range, 0..laid.texts[0].len());
    assert_eq!(line.cells.len(), 3);
}

#[test]
fn a_line_breaks_between_the_parts_of_a_box() {
    let laid = set(
        vec![object(vec![part(60.0, 10.0, 2.0), part(60.0, 10.0, 2.0)])],
        100.0,
        Autofit::None,
    );
    assert_eq!(laid.lines.len(), 2);
    assert_eq!(
        laid.objects
            .iter()
            .map(|o| (o.part, o.line))
            .collect::<Vec<_>>(),
        [(0, 0), (1, 1)]
    );
    assert_eq!(laid.lines[1].range.end, OBJECT.len_utf8());
}

#[test]
fn a_part_may_stand_on_a_line_of_its_own_and_shrinks_with_its_run() {
    let parts = vec![InlinePart {
        new_line: true,
        ends_line: true,
        ..part(40.0, 30.0, 5.0)
    }];
    let laid = set(
        vec![run("a", None), object(parts), run("b", None)],
        500.0,
        Autofit::Shrink {
            font_scale: 50.0,
            line_reduction: 0.0,
        },
    );
    assert_eq!(laid.lines.len(), 3);
    let held = &laid.objects[0];
    assert_eq!((held.line, held.scale), (1, 0.5));
    let line = &laid.lines[1];
    assert!(line.baseline - line.rect.y >= 15.0 && line.rect.width < 21.0);
}

#[test]
fn a_box_on_its_own_line_leaves_no_empty_line_after_it() {
    let parts = vec![InlinePart {
        new_line: true,
        ends_line: true,
        ..part(40.0, 10.0, 2.0)
    }];
    let laid = set(vec![object(parts)], 500.0, Autofit::None);
    assert_eq!(laid.lines.len(), 1);
}
