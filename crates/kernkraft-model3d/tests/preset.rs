// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The DrawingML camera, against squares exported by PowerPoint. Corners are in
//! half sides from the square's centre.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use kernkraft_model3d::*;

/// Measuring error of a corner in the export.
const WITHIN: f64 = 0.02;

fn assert_corners(camera: &Camera, measured: [[f64; 2]; 4]) {
    for [x, y] in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
        let p = camera.project(Vec3::new(x, y, 0.0)).unwrap();
        assert!(
            measured
                .iter()
                .any(|m| (m[0] - p.x).hypot(m[1] - p.y) < WITHIN),
            "({x}, {y}) went to ({:.3}, {:.3})",
            p.x,
            p.y
        );
    }
}

#[test]
fn rot_turns_as_powerpoint_draws_it() {
    let camera = Camera {
        rotation: camera_rotation(330.0, 40.0, 20.0),
        ..Camera::default()
    };
    assert_corners(
        &camera,
        [
            [-0.907, -0.252],
            [0.313, -1.379],
            [0.905, 0.248],
            [-0.315, 1.376],
        ],
    );
}

#[test]
fn the_far_side_of_a_turned_square_is_as_powerpoint_draws_it() {
    // A field of view of 90 degrees on this square put the eye 8.99 half sides
    // away.
    let camera = Camera {
        rotation: camera_rotation(0.0, 40.0, 0.0),
        projection: Projection::Perspective { eye_distance: 8.99 },
        ..Camera::default()
    };
    assert_corners(
        &camera,
        [
            [-0.717, -0.924],
            [0.823, -1.093],
            [0.823, 1.062],
            [-0.717, 0.944],
        ],
    );
}

#[test]
fn presets_hold_the_measured_views() {
    let above = PresetCamera::PerspectiveAbove.view();
    assert_eq!((above.lat, above.lon, above.rev), (339.6, 0.0, 0.0));
    assert!(above.fov.is_some());
    assert_eq!(PresetCamera::OrthographicFront.view().fov, None);
}

#[test]
fn isometric_and_oblique_presets_are_as_measured() {
    let top = PresetCamera::IsometricTopUp.view();
    assert_eq!((top.lat, top.lon, top.rev), (324.6, 314.7, 60.2));
    assert_eq!(PresetCamera::ObliqueLeft.view().shift, [-0.3, 0.0]);
    // 0.5 along the diagonal.
    assert_eq!(
        PresetCamera::LegacyObliqueBottomRight.view().shift,
        [0.354, 0.354]
    );
}

#[test]
fn an_oblique_camera_shifts_only_what_lies_behind() {
    let camera = Camera {
        projection: Projection::Oblique { shift: [-0.3, 0.0] },
        ..Camera::default()
    };
    let front = camera.project(Vec3::new(1.0, 2.0, 0.0)).unwrap();
    assert_eq!((front.x, front.y), (1.0, 2.0));
    let back = camera.project(Vec3::new(1.0, 2.0, -10.0)).unwrap();
    assert_eq!((back.x, back.y), (-2.0, 2.0));
}

#[test]
fn a_wider_field_of_view_brings_the_eye_nearer() {
    assert!((eye_distance(90.0) - 453.0).abs() < 1e-9);
    assert!(eye_distance(45.0) > eye_distance(90.0));
}
