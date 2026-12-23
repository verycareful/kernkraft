// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Dashes, compound lines, caps and line ends.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use kernkraft_scene::*;

fn line(stroke: Stroke) -> Pixels {
    let mut path = Path::new();
    path.move_to((0.0, 20.0));
    path.line_to((100.0, 20.0));
    painted(vec![Step::Stroke {
        path,
        paint: Paint::Solid(Rgba::BLACK),
        stroke,
    }])
}

fn solid(width: f64) -> Stroke {
    Stroke {
        width,
        ..Stroke::default()
    }
}

#[test]
fn each_preset_dash_has_its_lengths() {
    // ECMA-376 Part 1, 20.1.10.49, at a line 2 wide.
    let table: [(Dash, &[f64]); 11] = [
        (Dash::Solid, &[]),
        (Dash::Dot, &[2.0, 6.0]),
        (Dash::Dash, &[8.0, 6.0]),
        (Dash::LargeDash, &[16.0, 6.0]),
        (Dash::DashDot, &[8.0, 6.0, 2.0, 6.0]),
        (Dash::LargeDashDot, &[16.0, 6.0, 2.0, 6.0]),
        (Dash::LargeDashDotDot, &[16.0, 6.0, 2.0, 6.0, 2.0, 6.0]),
        (Dash::SystemDash, &[6.0, 2.0]),
        (Dash::SystemDot, &[2.0, 2.0]),
        (Dash::SystemDashDot, &[6.0, 2.0, 2.0, 2.0]),
        (Dash::SystemDashDotDot, &[6.0, 2.0, 2.0, 2.0, 2.0, 2.0]),
    ];
    for (dash, lengths) in table {
        assert_eq!(dash.lengths(2.0), lengths, "{dash:?}");
    }
    assert_eq!(Dash::Custom(vec![(3.0, 1.0)]).lengths(2.0), [6.0, 2.0]);
}

#[test]
fn a_dashed_line_is_painted_in_its_pieces() {
    let out = line(Stroke {
        dash: Dash::Dot,
        ..solid(2.0)
    });
    assert_eq!(at(&out, 1, 20)[3], 255);
    assert_eq!(at(&out, 4, 20)[3], 0);
    assert_eq!(at(&out, 8, 20)[3], 255);
}

#[test]
fn compound_lines_keep_their_bands() {
    let column = |compound| {
        let out = line(Stroke {
            compound,
            ..solid(30.0)
        });
        // Rows of a line that runs from 5 to 35.
        [8, 14, 20, 26, 32].map(|y| at(&out, 50, y)[3] == 255)
    };
    assert_eq!(column(Compound::Single), [true, true, true, true, true]);
    assert_eq!(column(Compound::Double), [true, true, false, true, true]);
    assert_eq!(column(Compound::ThickThin), [true, true, true, false, true]);
    assert_eq!(column(Compound::ThinThick), [true, false, true, true, true]);
    assert_eq!(column(Compound::Triple), [true, false, true, false, true]);
}

#[test]
fn caps_reach_half_the_width_past_the_end() {
    let past = |cap| {
        let out = line(Stroke { cap, ..solid(10.0) });
        (at(&out, 103, 20)[3], at(&out, 104, 15)[3])
    };
    assert_eq!(past(Cap::Flat), (0, 0));
    assert_eq!(past(Cap::Square), (255, 255));
    let (middle, corner) = past(Cap::Round);
    assert!(middle == 255 && corner == 0);
}

#[test]
fn a_line_end_stands_at_the_point_and_is_three_widths_large() {
    let end = Some(LineEnd {
        kind: EndKind::Triangle,
        width: EndSize::Medium,
        length: EndSize::Medium,
    });
    let out = line(Stroke {
        tail: end,
        ..solid(4.0)
    });
    // The base is 12 back from (100, 20) and 12 wide.
    assert_eq!(at(&out, 89, 24)[3], 255);
    assert_eq!(at(&out, 50, 24)[3], 0);
    assert_eq!(at(&out, 89, 13)[3], 0);
    assert_eq!(at(&out, 100, 20)[3], 0);
    assert_eq!(at(&out, 1, 24)[3], 0);
    let out = line(Stroke {
        head: end,
        ..solid(4.0)
    });
    assert_eq!(at(&out, 10, 24)[3], 255);
}
