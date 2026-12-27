// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Extrusion, against values worked out from the geometry.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use kernkraft_model3d::*;

fn outline(points: &[[f64; 2]], smooth: bool) -> Vec<OutlinePoint> {
    points
        .iter()
        .map(|&[x, y]| OutlinePoint { x, y, smooth })
        .collect()
}

const SQUARE: [[f64; 2]; 4] = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
/// An L: a 3 by 3 square with a 2 by 2 bite, so of area 5.
const ELL: [[f64; 2]; 6] = [
    [0.0, 0.0],
    [1.0, 0.0],
    [1.0, 2.0],
    [3.0, 2.0],
    [3.0, 3.0],
    [0.0, 3.0],
];

/// Six times the volume a closed mesh holds, positive when it faces outward.
fn six_volumes(mesh: &Mesh) -> f64 {
    let p = mesh.positions();
    mesh.triangles()
        .iter()
        .map(|&[a, b, c]| p[a as usize].dot(p[b as usize].cross(p[c as usize])))
        .sum()
}

#[test]
fn a_concave_outline_becomes_a_closed_solid_of_its_volume_either_way_round() {
    let mut backwards = ELL;
    backwards.reverse();
    for points in [ELL, backwards] {
        let mesh = extrude(&outline(&points, false), 4.0).unwrap();
        // Area 5 times depth 4.
        assert!((six_volumes(&mesh) - 120.0).abs() < 1e-9);
        // Four triangles a face and two for each of six walls.
        assert_eq!(mesh.triangles().len(), 20);
    }
}

#[test]
fn no_depth_gives_the_front_face_alone() {
    let mesh = extrude(&outline(&SQUARE, false), 0.0).unwrap();
    assert_eq!(mesh.triangles().len(), 2);
    assert!(mesh
        .normals()
        .iter()
        .all(|n| *n == Vec3::new(0.0, 0.0, 1.0)));
}

#[test]
fn corners_stay_sharp_and_curve_points_are_shared() {
    let sharp = extrude(&outline(&SQUARE, false), 1.0).unwrap();
    // Two faces of four, and four walls of four.
    assert_eq!(sharp.positions().len(), 24);
    let smooth = extrude(&outline(&SQUARE, true), 1.0).unwrap();
    // Two faces of four, and one front and back vertex a point.
    assert_eq!(smooth.positions().len(), 16);
}

#[test]
fn outlines_that_enclose_nothing_or_cross_are_refused() {
    let line = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]];
    let bow = [[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]];
    for points in [&line[..], &bow[..], &SQUARE[..2]] {
        assert_eq!(
            extrude(&outline(points, false), 1.0),
            Err(Error::BadOutline)
        );
    }
    assert_eq!(
        extrude(&outline(&SQUARE, false), -1.0),
        Err(Error::BadOutline)
    );
}
