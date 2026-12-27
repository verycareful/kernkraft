// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Cameras and the rasteriser, against values worked out from the geometry.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::f64::consts::{FRAC_PI_4, SQRT_2};

use kernkraft_model3d::*;

/// One white light from straight ahead on a matte surface: the colour itself.
const FLAT: Rig = Rig {
    ambient: [0.0; 3],
    lights: &[RigLight {
        colour: [1.0; 3],
        direction: [0.0, 0.0, -1.0],
        scale: 1.0,
        offset: 0.0,
        specular: false,
        diffuse: true,
    }],
};
const RED: [u8; 3] = [200, 10, 0];

/// A rectangle in the plane at `z`, seen from its outward side.
fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64, z: f64) -> Mesh {
    Mesh::new(
        vec![
            Vec3::new(x0, y0, z),
            Vec3::new(x1, y0, z),
            Vec3::new(x1, y1, z),
            Vec3::new(x0, y1, z),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    )
    .unwrap()
}

fn pixel(picture: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
    picture[(y * width + x) * 4..][..4].try_into().unwrap()
}

#[test]
fn orthographic_front_equals_the_flat_shape() {
    let mut canvas = Canvas::new(8, 4).unwrap();
    canvas.draw(
        &rectangle(2.0, 1.0, 6.5, 3.0, 0.0),
        &Camera::default(),
        RED,
        Material::Matte,
        &FLAT,
    );
    let picture = canvas.resolve();
    for y in 0..4 {
        for x in 0..8 {
            let expected = match (x, y) {
                (2..=5, 1..=2) => [200, 10, 0, 255],
                // The edge halves this column: two of the four samples.
                (6, 1..=2) => [100, 5, 0, 128],
                _ => [0; 4],
            };
            assert_eq!(pixel(&picture, 8, x, y), expected, "at {x}, {y}");
        }
    }
}

#[test]
fn a_cube_turned_45_degrees_has_these_corners() {
    let camera = Camera {
        rotation: Rotation::about_y(FRAC_PI_4),
        ..Camera::default()
    };
    for x in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                let p = camera.project(Vec3::new(x, y, z)).unwrap();
                assert!((p.x - (x + z) / SQRT_2).abs() < 1e-12);
                assert!((p.y - y).abs() < 1e-12);
                assert!((p.nearness - (z - x) / SQRT_2).abs() < 1e-12);
            }
        }
    }
}

#[test]
fn rotations_compose_in_the_order_they_are_applied() {
    let quarter = std::f64::consts::FRAC_PI_2;
    // +x goes to +y about z, and that goes to +z about x.
    let both = Rotation::about_z(quarter).then(Rotation::about_x(quarter));
    let turned = both.apply(Vec3::new(1.0, 0.0, 0.0));
    assert!((turned - Vec3::new(0.0, 0.0, 1.0)).dot(turned - Vec3::new(0.0, 0.0, 1.0)) < 1e-24);
}

#[test]
fn perspective_magnifies_what_is_nearer() {
    let camera = Camera {
        projection: Projection::Perspective { eye_distance: 4.0 },
        zoom: 10.0,
        centre: [5.0, 5.0],
        ..Camera::default()
    };
    let on_plane = camera.project(Vec3::new(1.0, 0.0, 0.0)).unwrap();
    assert_eq!((on_plane.x, on_plane.y), (15.0, 5.0));
    let nearer = camera.project(Vec3::new(1.0, 0.0, 2.0)).unwrap();
    assert_eq!(nearer.x, 25.0);
    assert!(nearer.nearness > on_plane.nearness);
    assert!(camera.project(Vec3::new(0.0, 0.0, 4.0)).is_none());
}

#[test]
fn the_nearer_face_covers_the_farther_in_either_order() {
    let near = rectangle(0.0, 0.0, 2.0, 2.0, 1.0);
    let far = rectangle(0.0, 0.0, 2.0, 2.0, 0.0);
    for near_first in [true, false] {
        let mut canvas = Canvas::new(2, 2).unwrap();
        let mut order = [(&near, RED), (&far, [0, 0, 255])];
        if !near_first {
            order.reverse();
        }
        for (mesh, colour) in order {
            canvas.draw(mesh, &Camera::default(), colour, Material::Matte, &FLAT);
        }
        assert_eq!(pixel(&canvas.resolve(), 2, 0, 0), [200, 10, 0, 255]);
    }
}

#[test]
fn a_shared_vertex_has_the_mean_normal_of_its_faces() {
    // Two faces of one area at a right angle, meeting along the y axis.
    let mesh = Mesh::new(
        vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
        ],
        vec![[2, 0, 1], [0, 3, 1]],
    )
    .unwrap();
    let shared = mesh.normals()[0];
    assert!((shared.x - 1.0 / SQRT_2).abs() < 1e-12, "{shared:?}");
    assert!((shared.z - 1.0 / SQRT_2).abs() < 1e-12, "{shared:?}");
}

#[test]
fn bad_input_is_refused() {
    assert_eq!(
        Mesh::new(vec![Vec3::default()], vec![[0, 0, 1]]),
        Err(Error::VertexOutOfRange { index: 1, count: 1 })
    );
    assert!(Canvas::new(u32::MAX, u32::MAX).is_err());
}
