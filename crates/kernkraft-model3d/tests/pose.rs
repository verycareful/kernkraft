// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Node transforms, animations, skins and morph targets.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::f64::consts::FRAC_1_SQRT_2;

use common::{floats, glb, triangle};
use kernkraft_fs::NoProgress;
use kernkraft_model3d::{read_glb, Model, ModelLimits, Vec3};
use serde_json::{json, Value};

fn read(asset: &Value, bin: &[u8]) -> Model {
    read_glb(&glb(asset, bin), &ModelLimits::default(), &NoProgress).unwrap()
}

fn near(a: Vec3, b: Vec3) -> bool {
    let d = a - b;
    d.dot(d) < 1e-10
}

/// The triangle, with accessors of `values` appended: each `(type, floats)`.
fn with(values: &[(&str, &[f32])]) -> (Value, Vec<u8>) {
    let (mut asset, mut bin) = triangle([0, 1, 2]);
    bin.resize(44, 0);
    for &(kind, numbers) in values {
        let width = match kind {
            "SCALAR" => 1,
            "VEC3" => 3,
            "VEC4" => 4,
            _ => 16,
        };
        let view = asset["bufferViews"].as_array().unwrap().len();
        asset["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": numbers.len() * 4}));
        asset["accessors"].as_array_mut().unwrap().push(
            json!({"bufferView": view, "componentType": 5126, "count": numbers.len() / width, "type": kind}),
        );
        bin.extend(floats(numbers));
    }
    asset["buffers"] = json!([{"byteLength": bin.len()}]);
    (asset, bin)
}

#[test]
fn a_child_stands_where_its_parents_put_it() {
    let (mut asset, bin) = triangle([0, 1, 2]);
    let quarter = [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2];
    asset["nodes"] = json!([
        {"children": [1], "translation": [10, 0, 0], "rotation": quarter},
        {"mesh": 0, "scale": [2, 2, 2]}
    ]);
    let posed = read(&asset, &bin).pose(None);
    // (1, 0, 0) doubled, turned a quarter about z, moved 10 along x.
    assert!(near(
        posed.primitives[0].positions[1],
        Vec3::new(10.0, 2.0, 0.0)
    ));
    assert!(near(
        posed.primitives[0].normals[0],
        Vec3::new(0.0, 0.0, 1.0)
    ));
    let (low, high) = posed.bounds().unwrap();
    assert!(near(low, Vec3::new(8.0, 0.0, 0.0)));
    assert!(near(high, Vec3::new(10.0, 2.0, 0.0)));
}

#[test]
fn a_mirroring_transform_is_told_apart() {
    let (mut asset, bin) = triangle([0, 1, 2]);
    asset["nodes"] = json!([{"mesh": 0, "scale": [-1, 1, 1]}]);
    let posed = read(&asset, &bin).pose(None);
    assert!(posed.primitives[0].mirrored);
    // The face still points out of the mirrored triangle's front.
    assert!(near(
        posed.primitives[0].normals[0],
        Vec3::new(0.0, 0.0, 1.0)
    ));
}

#[test]
fn animations_move_between_keys() {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let (mut asset, bin) = with(&[
        ("SCALAR", &[1.0, 3.0]),
        ("VEC3", &[0.0, 0.0, 0.0, 4.0, 0.0, 0.0]),
        ("VEC4", &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0]),
    ]);
    asset["animations"] = json!([{
        "name": "slide and turn",
        "channels": [
            {"sampler": 0, "target": {"node": 0, "path": "translation"}},
            {"sampler": 1, "target": {"node": 0, "path": "rotation"}}
        ],
        "samplers": [{"input": 2, "output": 3}, {"input": 2, "output": 4}]
    }]);
    let model = read(&asset, &bin);
    assert_eq!(model.animations[0].duration, 3.0);
    let at = |t| model.pose(Some((0, t))).primitives[0].positions[1];
    // Before the first key the first one holds; after the last, the last.
    assert!(near(at(0.0), Vec3::new(1.0, 0.0, 0.0)));
    assert!(near(at(9.0), Vec3::new(3.0, 0.0, 0.0)));
    // Half way: moved 2, turned a quarter of the half turn's two quarters.
    assert!(near(at(2.0), Vec3::new(2.0, 1.0, 0.0)));
    let turned = model.animations[0].channels[1].sample(2.0);
    assert!((turned[2] - f64::from(half)).abs() < 1e-6);
}

#[test]
fn a_cubic_key_follows_its_tangents() {
    let (mut asset, bin) = with(&[
        ("SCALAR", &[0.0, 2.0]),
        // In-tangent, value, out-tangent for each key.
        (
            "VEC3",
            &[
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 0.0, //
                0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            ],
        ),
    ]);
    asset["animations"] = json!([{
        "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}],
        "samplers": [{"input": 2, "output": 3, "interpolation": "CUBICSPLINE"}]
    }]);
    let model = read(&asset, &bin);
    // At u = 0.5: 0.125 * span 2 * tangent 4 + 0.5 * 2 = 2.
    let v = model.animations[0].channels[0].sample(1.0);
    assert!((v[0] - 2.0).abs() < 1e-12);
}

#[test]
fn a_skin_places_vertices_by_their_joints() {
    let (mut asset, mut bin) = with(&[]);
    let view = bin.len();
    // Every vertex: joint 0 by a quarter, joint 1 by three quarters.
    for _ in 0..3 {
        bin.extend([0_u8, 1, 0, 0]);
    }
    for _ in 0..3 {
        bin.extend(floats(&[0.25, 0.75, 0.0, 0.0]));
    }
    asset["bufferViews"].as_array_mut().unwrap().extend([
        json!({"buffer": 0, "byteOffset": view, "byteLength": 12}),
        json!({"buffer": 0, "byteOffset": view + 12, "byteLength": 48}),
    ]);
    asset["accessors"].as_array_mut().unwrap().extend([
        json!({"bufferView": 2, "componentType": 5121, "count": 3, "type": "VEC4"}),
        json!({"bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC4"}),
    ]);
    asset["buffers"] = json!([{"byteLength": bin.len()}]);
    asset["meshes"][0]["primitives"][0]["attributes"] =
        json!({"POSITION": 0, "JOINTS_0": 2, "WEIGHTS_0": 3});
    asset["skins"] = json!([{"joints": [1, 2]}]);
    asset["nodes"] = json!([
        {"mesh": 0, "skin": 0, "translation": [100, 0, 0]},
        {"translation": [4, 0, 0]},
        {"translation": [0, 8, 0]}
    ]);
    asset["scenes"] = json!([{"nodes": [0, 1, 2]}]);
    let posed = read(&asset, &bin).pose(None);
    // The mesh node's own transform does not count; 0.25 * (4, 0, 0) +
    // 0.75 * (0, 8, 0).
    assert!(near(
        posed.primitives[0].positions[0],
        Vec3::new(1.0, 6.0, 0.0)
    ));
}

#[test]
fn morph_targets_move_vertices_by_their_weights() {
    let (mut asset, bin) = with(&[("VEC3", &[0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 0.0, 0.0, 2.0])]);
    asset["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION": 2}]);
    asset["meshes"][0]["weights"] = json!([0.5]);
    let posed = read(&asset, &bin).pose(None);
    assert!(near(
        posed.primitives[0].positions[0],
        Vec3::new(0.0, 0.0, 1.0)
    ));
}
