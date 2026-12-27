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
        let mesh = extrude(&outline(&points, false), &[], 4.0).unwrap();
        // Area 5 times depth 4.
        assert!((six_volumes(&mesh) - 120.0).abs() < 1e-9);
        // Four triangles a face and two for each of six walls.
        assert_eq!(mesh.triangles().len(), 20);
    }
}

#[test]
fn no_depth_gives_the_front_face_alone() {
    let mesh = extrude(&outline(&SQUARE, false), &[], 0.0).unwrap();
    assert_eq!(mesh.triangles().len(), 2);
    assert!(mesh
        .normals()
        .iter()
        .all(|n| *n == Vec3::new(0.0, 0.0, 1.0)));
}

#[test]
fn corners_stay_sharp_and_curve_points_are_shared() {
    let sharp = extrude(&outline(&SQUARE, false), &[], 1.0).unwrap();
    // Two faces of four, and four walls of four.
    assert_eq!(sharp.positions().len(), 24);
    let smooth = extrude(&outline(&SQUARE, true), &[], 1.0).unwrap();
    // Two faces of four, and one front and back vertex a point.
    assert_eq!(smooth.positions().len(), 16);
}

#[test]
fn outlines_that_enclose_nothing_or_cross_are_refused() {
    let line = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]];
    let bow = [[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]];
    for points in [&line[..], &bow[..], &SQUARE[..2]] {
        assert_eq!(
            extrude(&outline(points, false), &[], 1.0),
            Err(Error::BadOutline)
        );
    }
    assert_eq!(
        extrude(&outline(&SQUARE, false), &[], -1.0),
        Err(Error::BadOutline)
    );
}

fn block(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<OutlinePoint> {
    outline(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]], false)
}

#[test]
fn holes_are_left_open_through_the_solid_either_way_round() {
    let mut reversed = block(4.0, 1.0, 5.0, 2.0);
    reversed.reverse();
    let holes = [block(1.0, 1.0, 2.0, 2.0), reversed];
    let mesh = extrude(&block(0.0, 0.0, 7.0, 3.0), &holes, 2.0).unwrap();
    // Area 21 less two of 1, times depth 2.
    assert!((six_volumes(&mesh) - 228.0).abs() < 1e-9);
    // A face of 12 points and two cuts is 14 triangles; 12 walls of two.
    assert_eq!(mesh.triangles().len(), 14 * 2 + 24);
}

#[test]
fn a_hole_out_of_place_and_a_crossing_edge_are_refused() {
    let square = block(0.0, 0.0, 4.0, 4.0);
    for holes in [
        vec![block(5.0, 1.0, 6.0, 2.0)],
        vec![block(3.0, 1.0, 5.0, 2.0)],
        vec![block(1.0, 1.0, 3.0, 3.0), block(1.5, 1.5, 2.0, 2.0)],
    ] {
        assert_eq!(extrude(&square, &holes, 1.0), Err(Error::BadOutline));
    }
    // Crosses itself but still encloses more one way than the other.
    let fish = [[0.0, 0.0], [4.0, 4.0], [4.0, 0.0], [0.0, 2.0]];
    assert_eq!(
        extrude(&outline(&fish, false), &[], 1.0),
        Err(Error::BadOutline)
    );
}
