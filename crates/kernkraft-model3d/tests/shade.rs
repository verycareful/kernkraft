// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Shading, against colours taken from PowerPoint's export of a square of
//! (47, 111, 176) in the warm matte material.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use kernkraft_model3d::*;

const SHAPE: [u8; 3] = [47, 111, 176];
/// The export's colours are a step or two from the arithmetic.
const WITHIN: u8 = 4;

/// The middle pixel of a large square turned by `rotation`.
fn colour(rig: LightRig, rotation: Rotation) -> [u8; 3] {
    let square = Mesh::new(
        vec![
            Vec3::new(-8.0, -8.0, 0.0),
            Vec3::new(8.0, -8.0, 0.0),
            Vec3::new(8.0, 8.0, 0.0),
            Vec3::new(-8.0, 8.0, 0.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    )
    .unwrap();
    let camera = Camera {
        rotation,
        centre: [2.0, 2.0],
        ..Camera::default()
    };
    let mut canvas = Canvas::new(4, 4).unwrap();
    canvas.draw(&square, &camera, SHAPE, Material::WarmMatte, &rig.rig());
    let picture = canvas.resolve();
    [picture[40], picture[41], picture[42]]
}

fn assert_near(got: [u8; 3], exported: [u8; 3]) {
    assert!(
        got.iter()
            .zip(exported)
            .all(|(&a, b)| a.abs_diff(b) <= WITHIN),
        "{got:?} against {exported:?}"
    );
}

#[test]
fn a_face_seen_square_on_has_powerpoints_colour() {
    let front = Rotation::IDENTITY;
    assert_near(colour(LightRig::ThreePoint, front), [53, 120, 188]);
    assert_near(colour(LightRig::Balanced, front), [51, 113, 174]);
    // Its ambient is 1.5 and one light takes 0.5 away.
    assert_near(colour(LightRig::BrightRoom, front), [46, 110, 175]);
}

#[test]
fn the_lights_stand_where_powerpoint_has_them() {
    // Faces whose normals lean 0.75 to one side, as on the export's bevels.
    let tilt = 0.75_f64.asin();
    let left = Rotation::about_y(-tilt);
    let right = Rotation::about_y(tilt);
    assert_near(colour(LightRig::Harsh, left), [78, 179, 255]);
    assert_near(colour(LightRig::Harsh, right), [12, 30, 48]);
    // About x, a positive turn takes the normal towards -y, the top.
    let top = Rotation::about_x(tilt);
    let bottom = Rotation::about_x(-tilt);
    assert_near(colour(LightRig::Morning, top), [16, 40, 54]);
    assert_near(colour(LightRig::Morning, bottom), [58, 135, 199]);
}
