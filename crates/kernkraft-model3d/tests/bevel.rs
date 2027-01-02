// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Bevel profiles, against the curves of [MS-OI29500] 2.1.1316.

use kernkraft_model3d::Bevel;

fn close(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

#[test]
fn angle_is_one_straight_cut() {
    assert_eq!(Bevel::Angle.profile(8), [[0.0, 0.0], [1.0, 1.0]]);
}

#[test]
fn circle_passes_through_the_middle_of_its_curve() {
    let points = Bevel::Circle.profile(2);
    // Half way along: (3 c1 + 3 c2 + end) / 8.
    assert!(close(points[1], [0.29139875, 0.70860125]), "{points:?}");
    assert!(close(points[2], [1.0, 1.0]));
}

#[test]
fn height_is_stretched_to_fill_and_inset_is_not() {
    // Cross stops at x = 0.6, so 0.5 is five sixths of the height.
    let cross = Bevel::Cross.profile(1);
    assert!(close(cross[cross.len() - 1], [1.0, 1.0]), "{cross:?}");
    assert!(close(cross[cross.len() - 2], [5.0 / 6.0, 0.9]), "{cross:?}");
    // Soft round ends a third of the way in.
    let soft = Bevel::SoftRound.profile(1);
    assert!(close(soft[soft.len() - 1], [1.0, 0.33333]), "{soft:?}");
}
