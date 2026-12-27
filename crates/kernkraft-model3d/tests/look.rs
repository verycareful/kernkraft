// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Light rigs and materials, against the tables of [MS-OI29500] 2.1.1274 and
//! 2.1.1334.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use kernkraft_model3d::*;

const SHAPE: Rgba = [0.6, 0.3, 0.0, 1.0];

fn close(a: Rgba, b: Rgba) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

#[test]
fn rigs_hold_the_published_lights() {
    let three = LightRig::ThreePoint.rig();
    assert_eq!(three.ambient, [0.0; 3]);
    assert_eq!(three.lights.len(), 3);
    assert_eq!(three.lights[0].colour, [1.141; 3]);
    assert_eq!(three.lights[0].direction, [-0.6515, -0.2693, -0.7093]);
    let key = three.lights[0].towards();
    // Up, to the left and in front.
    assert!(key.x < 0.0 && key.y < 0.0 && key.z > 0.0, "{key:?}");
    let soft = LightRig::Soft.rig();
    assert_eq!((soft.lights[0].scale, soft.lights[0].offset), (0.5, 0.5));
    let bright = LightRig::BrightRoom.rig();
    assert_eq!(bright.lights[2].colour, [-0.5; 3]);
    assert!(!bright.lights[0].specular && bright.lights[0].diffuse);
}

#[test]
fn materials_work_the_shape_colour_as_published() {
    let matte = Material::Matte.surface(SHAPE);
    assert_eq!((matte.diffuse, matte.specular_power), (SHAPE, 0.0));
    let powder = Material::Powder.surface(SHAPE);
    assert!(close(powder.diffuse, [0.8, 0.65, 0.5, 1.0]));
    // Lerp to white by 0.2, then "brighten" by 1.4: c * -0.4 + 1.4.
    let metal = Material::Metal.surface(SHAPE);
    assert!(
        close(metal.specular, [1.128, 1.224, 1.32, 1.0]),
        "{metal:?}"
    );
    assert!(metal.metal);
    let flat = Material::Flat.surface(SHAPE);
    assert_eq!((flat.emissive, flat.ambient), (SHAPE, [0.0, 0.0, 0.0, 1.0]));
    let clear = Material::Clear.surface(SHAPE);
    assert_eq!((clear.diffuse[3], clear.ambient[3]), (0.1, 1.0));
}
