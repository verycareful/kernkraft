// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text in its box: insets, anchoring, columns, wrapping, direction, turn,
//! overflow and autofit. Positions follow from the box's geometry and the
//! single line height of 1.2 times the size.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod text;

use kernkraft_typeset::fit::fit;
use kernkraft_typeset::frame::{Anchor, Autofit, Columns, Direction, Frame, Insets, Overflow};
use kernkraft_typeset::line::TextLayout;
use kernkraft_typeset::paragraph::{layout, Align, Paragraph, ParagraphStyle};
use text::{close, fonts, plain, run, styled, width_of, SIZE};

const LINE: f64 = 1.2 * SIZE;

fn set_in(paragraphs: &[Paragraph], frame: &Frame) -> TextLayout {
    layout(paragraphs, frame, &fonts()).unwrap()
}

/// Where the start of line `line`'s baseline is in the box.
fn start(set: &TextLayout, line: usize) -> (f64, f64) {
    let line = &set.lines[line];
    set.to_box.apply((line.rect.x, line.baseline))
}

fn lines(count: usize) -> Vec<Paragraph> {
    vec![plain("x"); count]
}

fn near(actual: (f64, f64), expected: (f64, f64)) {
    close(actual.0, expected.0);
    close(actual.1, expected.1);
}

#[test]
fn insets_and_anchor_place_the_block() {
    let mut frame = Frame::new(200.0, 100.0);
    frame.insets = Insets {
        left: 7.2,
        top: 3.6,
        right: 7.2,
        bottom: 3.6,
    };
    let top = start(&set_in(&lines(2), &frame), 0);
    close(top.0, 7.2);
    frame.anchor = Anchor::Middle;
    let middle = start(&set_in(&lines(2), &frame), 0);
    close(middle.1 - top.1, (92.8 - 2.0 * LINE) / 2.0);
    frame.anchor = Anchor::Bottom;
    let bottom = start(&set_in(&lines(2), &frame), 0);
    close(bottom.1 - top.1, 92.8 - 2.0 * LINE);
    frame.anchor_centre = true;
    let centred = start(&set_in(&lines(2), &frame), 0);
    close(centred.0, 7.2 + (185.6 - width_of("x")) / 2.0);
}

#[test]
fn columns_fill_in_order_with_their_gap() {
    let mut frame = Frame::new(210.0, 2.0 * LINE + 1.0);
    frame.columns = Columns {
        count: 3,
        spacing: 15.0,
        right_to_left: false,
    };
    let set = set_in(&lines(7), &frame);
    let at: Vec<(f64, f64)> = set.lines.iter().map(|l| (l.rect.x, l.rect.y)).collect();
    // Columns (210 - 2 x 15) / 3 = 60 wide, the last holding what is left.
    let expected = [
        (0.0, 0.0),
        (0.0, LINE),
        (75.0, 0.0),
        (75.0, LINE),
        (150.0, 0.0),
        (150.0, LINE),
        (150.0, 2.0 * LINE),
    ];
    for (actual, expected) in at.iter().zip(expected) {
        near(*actual, expected);
    }
    close(set.height, 3.0 * LINE);
    frame.columns.right_to_left = true;
    close(set_in(&lines(7), &frame).lines[0].rect.x, 150.0);
}

#[test]
fn text_that_does_not_wrap_hangs_out_by_its_alignment() {
    let text = "one two three";
    let width = width_of(text);
    for (align, x) in [
        (Align::Left, 0.0),
        (Align::Center, (20.0 - width) / 2.0),
        (Align::Right, 20.0 - width),
    ] {
        let mut frame = Frame::new(20.0, 100.0);
        frame.wrap = false;
        let style = ParagraphStyle {
            align,
            ..ParagraphStyle::default()
        };
        let set = set_in(&[styled(text, style)], &frame);
        assert_eq!(set.lines.len(), 1);
        close(set.lines[0].rect.x, x);
    }
}

#[test]
fn each_direction_turns_the_lines_its_own_way() {
    let mut frame = Frame::new(100.0, 200.0);
    let flat = set_in(&lines(2), &Frame::new(200.0, 100.0));
    let baseline = flat.lines[0].baseline;
    for (direction, first, second) in [
        (
            Direction::Vertical,
            (100.0 - baseline, 0.0),
            (100.0 - LINE - baseline, 0.0),
        ),
        (
            Direction::Vertical270,
            (baseline, 200.0),
            (LINE + baseline, 200.0),
        ),
        // Left to right, the top of each letter still to the right.
        (
            Direction::MongolianVertical,
            (LINE - baseline, 0.0),
            (2.0 * LINE - baseline, 0.0),
        ),
    ] {
        frame.direction = direction;
        let set = set_in(&lines(2), &frame);
        near(start(&set, 0), first);
        near(start(&set, 1), second);
    }
}

#[test]
fn vertical_east_asian_keeps_upright_letters() {
    let mut frame = Frame::new(100.0, 200.0);
    frame.direction = Direction::EastAsianVertical;
    let set = set_in(&[plain("a\u{65E5}b")], &frame);
    let upright: Vec<bool> = set.glyphs.iter().map(|g| g.turn_about.is_some()).collect();
    assert_eq!(upright, [false, true, false]);
    let (x, y) = set.glyphs[1].turn_about.unwrap();
    close(x, set.glyphs[1].x + width_of("\u{65E5}") / 2.0);
    assert!(y < set.lines[0].baseline);
    frame.direction = Direction::Vertical;
    let set = set_in(&[plain("a\u{65E5}b")], &frame);
    assert!(set.glyphs.iter().all(|g| g.turn_about.is_none()));
}

#[test]
fn stacked_letters_stand_one_above_another() {
    let mut frame = Frame::new(100.0, 3.0 * LINE + 1.0);
    frame.direction = Direction::Stacked;
    let set = set_in(&[plain("iWiW")], &frame);
    // Each takes a line's height down the column, three to a column.
    assert_eq!(set.lines.len(), 2);
    let turns: Vec<(f64, f64)> = set
        .glyphs
        .iter()
        .map(|g| set.to_box.apply(g.turn_about.unwrap()))
        .collect();
    close(turns[1].1 - turns[0].1, LINE);
    close(turns[2].1 - turns[1].1, LINE);
    close(turns[0].0, turns[2].0);
    assert!(turns[3].0 > turns[0].0);
    frame.direction = Direction::StackedRightToLeft;
    let set = set_in(&[plain("iWiW")], &frame);
    let x = |i: usize| set.to_box.apply(set.glyphs[i].turn_about.unwrap()).0;
    assert!(x(3) < x(0));
}

#[test]
fn a_turned_box_turns_its_text_about_its_middle() {
    let mut frame = Frame::new(200.0, 100.0);
    frame.rotation = 180.0;
    let set = set_in(&lines(1), &frame);
    let line = &set.lines[0];
    near(start(&set, 0), (200.0, 100.0 - line.baseline));
    near(set.to_box.undo(start(&set, 0)), (0.0, line.baseline));
}

#[test]
fn text_past_the_bottom_is_clipped_or_ends_in_an_ellipsis() {
    let mut frame = Frame::new(200.0, 2.0 * LINE + 1.0);
    let set = set_in(&lines(4), &frame);
    assert_eq!((set.shown, set.clip), (4, None));
    frame.overflow = Overflow::Clip;
    let set = set_in(&lines(4), &frame);
    assert_eq!(set.shown, 2);
    assert_eq!(set.clip.map(|c| c.height), Some(2.0 * LINE + 1.0));
    assert!(set.ellipsis.is_empty());
    frame.overflow = Overflow::Ellipsis;
    let set = set_in(&lines(4), &frame);
    let dots = &set.glyphs[set.ellipsis.clone()];
    assert_eq!(dots.len(), 1);
    close(dots[0].x, width_of("x"));
    close(dots[0].y, set.lines[1].baseline);
}

/// 24 point text at a font scale of 70% and a reduction of 20% is drawn by
/// PowerPoint at 17 points on lines 16.32 high.
#[test]
fn stored_font_scale_is_used_until_text_changes() {
    let mut text = run("x\u{b}x");
    text.size = 24.0;
    let paragraphs = [Paragraph {
        runs: vec![text],
        style: ParagraphStyle::default(),
    }];
    let mut frame = Frame::new(400.0, 400.0);
    frame.autofit = Autofit::Shrink {
        font_scale: 70.0,
        line_reduction: 20.0,
    };
    let set = set_in(&paragraphs, &frame);
    close(set.glyphs[0].size, 17.0);
    close(set.lines[1].rect.y - set.lines[0].rect.y, 16.32);
    // Room for the whole text at its own size: fitting it again says so.
    let again = fit(&paragraphs, &frame, &fonts()).unwrap();
    assert_eq!(
        again,
        Autofit::Shrink {
            font_scale: 100.0,
            line_reduction: 0.0
        }
    );
}

#[test]
fn fitting_takes_the_first_step_that_holds_the_text() {
    let mut frame = Frame::new(400.0, 4.0 * LINE * 0.9);
    frame.autofit = Autofit::Shrink {
        font_scale: 100.0,
        line_reduction: 0.0,
    };
    let step = |count| match fit(&lines(count), &frame, &fonts()).unwrap() {
        Autofit::Shrink {
            font_scale,
            line_reduction,
        } => (font_scale, line_reduction),
        other => panic!("{other:?}"),
    };
    assert_eq!(step(3), (100.0, 0.0));
    assert_eq!(step(4), (100.0, 10.0));
    assert_eq!(step(100), (25.0, 20.0));
}

#[test]
fn grow_changes_the_shape_height() {
    let mut frame = Frame::new(200.0, 20.0);
    frame.insets.top = 3.0;
    frame.insets.bottom = 4.0;
    assert_eq!(set_in(&lines(3), &frame).size, (200.0, 20.0));
    frame.autofit = Autofit::Grow;
    let size = set_in(&lines(3), &frame).size;
    near(size, (200.0, 3.0 * LINE + 7.0));
    frame.wrap = false;
    let size = set_in(&[plain("one two")], &frame).size;
    near(size, (width_of("one two"), LINE + 7.0));
    frame.wrap = true;
    frame.direction = Direction::Vertical;
    near(set_in(&lines(3), &frame).size, (3.0 * LINE, 20.0));
}

/// The autofit slide PowerPoint fitted itself: 24 point Calibri in a box 600
/// by 150 points, which it stores at 70% with a reduction of 20%. At that
/// scale the lines are PowerPoint's own.
#[test]
#[ignore = "needs the reference decks: KERN_REFERENCE_DIR"]
fn a_stored_shrink_sets_powerpoints_lines() {
    let Some(reference) = std::env::var_os("KERN_REFERENCE_DIR") else {
        eprintln!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let path = std::path::Path::new(&reference).join("made-calibri/text/text.json");
    let dump: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    // The slide's second shape is the fitted box, after its title.
    let shape = dump["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|shape| shape["slide"] == 4)
        .nth(1)
        .unwrap();
    let theirs: Vec<&str> = shape["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["text"].as_str().unwrap())
        .collect();
    let mut text = run(&theirs.concat());
    text.size = 24.0;
    let paragraphs = [Paragraph {
        runs: vec![text],
        style: ParagraphStyle::default(),
    }];
    let mut frame = Frame::new(600.0, 150.0);
    frame.insets = Insets {
        left: 7.2,
        top: 3.6,
        right: 7.2,
        bottom: 3.6,
    };
    frame.autofit = Autofit::Shrink {
        font_scale: 70.0,
        line_reduction: 20.0,
    };
    let set = set_in(&paragraphs, &frame);
    let ours: Vec<&str> = set
        .lines
        .iter()
        .map(|line| &paragraphs[0].runs[0].text[line.range.clone()])
        .collect();
    assert_eq!(ours, theirs);
}
