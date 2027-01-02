// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Offsets and the bevel limit, against values worked out from the geometry.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use kernkraft_model3d::*;

fn block(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<OutlinePoint> {
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
        .iter()
        .map(|&[x, y]| OutlinePoint {
            x,
            y,
            smooth: false,
        })
        .collect()
}

#[test]
fn moving_inward_shrinks_the_outline_and_grows_its_holes() {
    let holes = [block(4.0, 4.0, 6.0, 6.0)];
    let moved = offset(&block(0.0, 0.0, 10.0, 10.0), &holes, 1.0).unwrap();
    assert_eq!(moved.outline, block(1.0, 1.0, 9.0, 9.0));
    // The hole runs the other way round.
    let mut grown = block(3.0, 3.0, 7.0, 7.0);
    grown.reverse();
    assert_eq!(moved.holes, vec![grown]);
    let out = offset(&block(0.0, 0.0, 10.0, 10.0), &[], -2.0).unwrap();
    assert_eq!(out.outline, block(-2.0, -2.0, 12.0, 12.0));
}

#[test]
fn a_distance_the_shape_cannot_take_is_refused() {
    // Past the middle the edges turn round.
    assert_eq!(
        offset(&block(0.0, 0.0, 4.0, 4.0), &[], 3.0),
        Err(Error::BadOutline)
    );
    // The hole grows into the outline.
    let holes = [block(1.0, 4.0, 5.0, 6.0)];
    assert_eq!(
        offset(&block(0.0, 0.0, 10.0, 10.0), &holes, 0.75),
        Err(Error::BadOutline)
    );
}

#[test]
fn bevel_width_is_clamped_to_half_the_shape() {
    let shape = block(0.0, 0.0, 10.0, 4.0);
    assert_eq!(bevel_width(&shape, 1.5), 1.5);
    assert_eq!(bevel_width(&shape, 9.0), 2.0);
    assert_eq!(bevel_width(&shape, -1.0), 0.0);
}
