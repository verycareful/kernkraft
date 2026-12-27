// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Bevelled solids, against values worked out from the geometry.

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

/// Six times the volume a closed mesh holds.
fn six_volumes(mesh: &Mesh) -> f64 {
    let p = mesh.positions();
    mesh.triangles()
        .iter()
        .map(|&[a, b, c]| p[a as usize].dot(p[b as usize].cross(p[c as usize])))
        .sum()
}

fn chamfer(width: f64) -> TopBevel {
    TopBevel {
        profile: Bevel::Angle,
        width,
        height: 1.0,
        steps: 1,
    }
}

#[test]
fn an_angle_bevel_adds_a_frustum_to_the_solid() {
    let mesh = bevelled(&block(0.0, 0.0, 10.0, 10.0), &[], 2.0, chamfer(1.0)).unwrap();
    // The prism 10 by 10 by 2, and a frustum of height 1 between squares of
    // area 100 and 64: (100 + 64 + 80) / 3.
    let expected = 200.0 + 244.0 / 3.0;
    assert!((six_volumes(&mesh) - 6.0 * expected).abs() < 1e-9);
    let top = mesh
        .positions()
        .iter()
        .map(|p| p.z)
        .fold(f64::NEG_INFINITY, f64::max);
    assert_eq!(top, 1.0);
}

#[test]
fn a_bevel_round_a_hole_slopes_into_it_from_the_face() {
    let holes = [block(4.0, 4.0, 6.0, 6.0)];
    let mesh = bevelled(&block(0.0, 0.0, 10.0, 10.0), &holes, 2.0, chamfer(1.0)).unwrap();
    // Prism 96 by 2; the outer frustum 244 / 3, less the space above the hole,
    // which widens from 4 to 16: (4 + 16 + 8) / 3.
    let expected = 192.0 + (244.0 - 28.0) / 3.0;
    assert!((six_volumes(&mesh) - 6.0 * expected).abs() < 1e-9);
}

#[test]
fn a_shape_too_narrow_for_the_bevel_is_refused() {
    let holes = [block(1.0, 4.0, 5.0, 6.0)];
    assert_eq!(
        bevelled(&block(0.0, 0.0, 10.0, 10.0), &holes, 1.0, chamfer(0.75)),
        Err(Error::BadOutline)
    );
}
