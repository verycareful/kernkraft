// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! The area each entrance and exit filter leaves showing. They are the shapes
//! of the slide transitions of the same names, drawn over the target's box.
//! The word in a wipe's brackets names the side it starts from, as PowerPoint
//! writes it: `wipe(down)` is its "From Bottom".

use super::Clip;
use crate::transition::{Side, Transition, TransitionKind};

pub fn shown(clip: &Clip) -> Vec<Vec<(f64, f64)>> {
    use TransitionKind as K;
    let word = clip.subtype.as_str();
    // Each filter's kind, with its direction and orientation arriving.
    let (kind, direction, orientation) = match clip.filter.as_str() {
        "wipe" => {
            let travel = match word {
                "down" => "u",
                "up" => "d",
                "left" => "r",
                _ => "l",
            };
            (K::Wipe, travel, "")
        }
        "blinds" => (K::Blinds, if word == "vertical" { "vert" } else { "" }, ""),
        "randombar" => (
            K::RandomBars,
            if word == "vertical" { "vert" } else { "" },
            "",
        ),
        "checkerboard" => (
            K::Checkerboard,
            if word == "down" { "vert" } else { "" },
            "",
        ),
        "barn" => (
            K::Split,
            if word.starts_with("in") { "in" } else { "out" },
            if word.ends_with("Vertical") {
                "vert"
            } else {
                "horz"
            },
        ),
        "strips" => {
            let travel = match word {
                "downLeft" => "ld",
                "upLeft" => "lu",
                "downRight" => "rd",
                _ => "ru",
            };
            (K::Strips, travel, "")
        }
        "box" | "diamond" => (K::Diamond, "", ""),
        "circle" => (K::Circle, "", ""),
        "plus" => (K::Plus, "", ""),
        "wedge" => (K::Wedge, "", ""),
        "wheel" => (K::Wheel, "", ""),
        "dissolve" => (K::Dissolve, "", ""),
        _ => return vec![vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]],
    };
    // Leaving runs the arrival backwards, from the side across.
    let (run, direction) = if clip.out {
        let across = match direction {
            "u" => "d",
            "d" => "u",
            "l" => "r",
            "r" => "l",
            other => other,
        };
        (1.0 - clip.progress, across)
    } else {
        (clip.progress, direction)
    };
    let transition = Transition {
        kind,
        duration: 1.0,
        direction: direction.to_owned(),
        orientation: orientation.to_owned(),
        spokes: word.parse().unwrap_or(1),
        ..Transition::default()
    };
    if clip.filter == "box" {
        return vec![boxed(run)];
    }
    let frame = transition.at(run);
    // Past the end the whole new slide shows, and before the start none of it.
    frame
        .pieces
        .into_iter()
        .filter(|p| p.side == Side::To)
        .map(|p| p.vertices.into_iter().map(|v| v.source).collect())
        .collect()
}

/// A rectangle growing from the middle.
fn boxed(run: f64) -> Vec<(f64, f64)> {
    let (low, high) = (0.5 - run / 2.0, 0.5 + run / 2.0);
    vec![(low, low), (high, low), (high, high), (low, high)]
}
