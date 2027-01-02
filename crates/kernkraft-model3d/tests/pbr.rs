// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The model renderer, against PowerPoint's framing of a cube and values
//! worked out from the material equations.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::f64::consts::FRAC_PI_4;

use common::{floats, glb};
use kernkraft_fs::NoProgress;
use kernkraft_model3d::*;
use serde_json::{json, Value};

/// EMU in a metre: a slide's model lengths.
const METRE: f64 = 36_000_000.0;
/// The camera PowerPoint writes for a model, `am3d:pos z="81469202"`.
const DISTANCE: f64 = 81_469_202.0 / METRE;

/// A square from (-1, -1) to (1, 1) in the z = 0 plane, facing +z, with
/// texture coordinates (0, 0) at its top left.
fn square(material: Value) -> Model {
    let mut bin = floats(&[
        -1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0, 1.0, 0.0, -1.0, 1.0, 0.0,
    ]);
    bin.extend(floats(&[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]));
    bin.extend([0_u8, 1, 2, 0, 2, 3, 0, 0]);
    let mut png = std::io::Cursor::new(Vec::new());
    // Red on the left, green on the right.
    image::RgbaImage::from_fn(2, 1, |x, _| {
        image::Rgba(if x == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        })
    })
    .write_to(&mut png, image::ImageFormat::Png)
    .unwrap();
    let png = png.into_inner();
    bin.extend(&png);
    let asset = json!({
        "asset": {"version": "2.0"},
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "indices": 2, "material": 0}]}],
        "materials": [material],
        "images": [{"bufferView": 3}],
        "samplers": [{"magFilter": 9728, "wrapS": 33071, "wrapT": 33071}],
        "textures": [{"source": 0, "sampler": 0}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 2, "componentType": 5121, "count": 6, "type": "SCALAR"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 32},
            {"buffer": 0, "byteOffset": 80, "byteLength": 6},
            {"buffer": 0, "byteOffset": 88, "byteLength": png.len()}
        ],
        "buffers": [{"byteLength": bin.len()}]
    });
    read_glb(&glb(&asset, &bin), &ModelLimits::default(), &NoProgress).unwrap()
}

/// Looking down -z at the origin, with only an ambient light of `ambient`.
fn view(ambient: f64) -> ModelView {
    ModelView {
        place: Affine::IDENTITY,
        eye: Eye {
            position: Vec3::new(0.0, 0.0, 4.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            look_at: Vec3::default(),
            lens: Lens::Orthographic { unit: 0.25 },
        },
        lighting: Lighting {
            ambient: [ambient; 3],
            lights: Vec::new(),
        },
        viewport: 40.0,
        centre: [20.0, 20.0],
    }
}

fn pixel(picture: &[u8], x: usize, y: usize) -> [u8; 4] {
    picture[(y * 40 + x) * 4..][..4].try_into().unwrap()
}

/// The sRGB byte of the tone curve 1 - exp(-x).
fn shown(x: f64) -> u8 {
    let v: f64 = 1.0 - (-x).exp();
    let s = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

fn draw(model: &Model, view: &ModelView) -> Vec<u8> {
    render(model, &model.pose(None), view, 40, 40).unwrap()
}

#[test]
fn a_cube_is_framed_as_powerpoint_frames_it() {
    // The reference cube is two units across, so half a metre to the unit;
    // PowerPoint's frame for it turned 45 degrees about y, in EMU, and its
    // viewport's size.
    let (frame, viewport) = ([4_197_679.0, 4_317_141.0], 5_564_672.0);
    let corners: Vec<Vec3> = (0..8)
        .map(|i| {
            let side = |bit: u32| if i >> bit & 1 == 1 { 1.0 } else { -1.0 };
            Vec3::new(side(0), side(1), side(2))
        })
        .collect();
    let posed = Posed {
        primitives: vec![PosedPrimitive {
            mesh: 0,
            primitive: 0,
            positions: corners,
            normals: Vec::new(),
            mirrored: false,
        }],
    };
    let mut seen = view(1.0);
    let half = std::f64::consts::FRAC_1_SQRT_2 * 0.5;
    seen.place = Affine([
        [half, 0.0, half, 0.0],
        [0.0, 0.5, 0.0, 0.0],
        [-half, 0.0, half, 0.0],
    ]);
    seen.eye.position = Vec3::new(0.0, 0.0, DISTANCE);
    seen.eye.lens = Lens::Perspective { fov: FRAC_PI_4 };
    seen.viewport = viewport;
    let [across, down] = reach(&posed, &seen).unwrap();
    assert!((2.0 * across * viewport - frame[0]).abs() < 3.0);
    assert!((2.0 * down * viewport - frame[1]).abs() < 3.0);
}

#[test]
fn ambient_light_shows_the_texture_the_right_way_round() {
    let model = square(json!({"pbrMetallicRoughness": {
        "baseColorTexture": {"index": 0}, "metallicFactor": 0.0
    }}));
    let picture = draw(&model, &view(0.2));
    // Ten pixels to the unit: the square covers 10 to 30.
    let lit = shown(0.2 * 5.35);
    assert_eq!(pixel(&picture, 12, 20), [lit, 0, 0, 255]);
    assert_eq!(pixel(&picture, 27, 20), [0, lit, 0, 255]);
    assert_eq!(pixel(&picture, 5, 20), [0; 4]);
    assert_eq!(pixel(&picture, 20, 35), [0; 4]);
}

#[test]
fn a_face_seen_from_behind_shows_only_where_double_sided() {
    let turned = |double_sided: bool| {
        let model = square(json!({"doubleSided": double_sided}));
        let mut behind = view(0.2);
        behind.eye.position = Vec3::new(0.0, 0.0, -4.0);
        pixel(&draw(&model, &behind), 20, 20)[3]
    };
    assert_eq!(turned(false), 0);
    assert_eq!(turned(true), 255);
}

#[test]
fn alpha_cuts_away_or_lets_through() {
    let material = |mode: &str, alpha: f64| {
        square(json!({
            "alphaMode": mode,
            "pbrMetallicRoughness": {"baseColorFactor": [1.0, 1.0, 1.0, alpha], "metallicFactor": 0.0}
        }))
    };
    let at = |model: &Model| pixel(&draw(model, &view(0.2)), 20, 12);
    assert_eq!(at(&material("MASK", 0.4))[3], 0);
    assert_eq!(at(&material("OPAQUE", 0.4))[3], 255);
    let half = at(&material("BLEND", 0.4));
    // Premultiplied: 0.4 of 255 alpha, and 0.4 of the lit white.
    assert_eq!(half[3], 102);
    assert_eq!(half[0], (f64::from(shown(0.2 * 5.35)) * 0.4).round() as u8);
}

#[test]
fn a_light_from_the_front_brightens_and_one_from_behind_does_not() {
    let model = square(json!({"pbrMetallicRoughness": {
        "baseColorFactor": [0.5, 0.5, 0.5, 1.0], "metallicFactor": 0.0
    }}));
    let lit_from = |z: f64| {
        let mut seen = view(0.0);
        seen.lighting.lights.push(ModelLight::Directional {
            towards: Vec3::new(0.0, 0.0, z),
            colour: [1.0; 3],
            illuminance: 1.0,
        });
        pixel(&draw(&model, &seen), 20, 20)
    };
    assert_eq!(lit_from(-1.0), [0, 0, 0, 255]);
    let front = lit_from(1.0)[0];
    // Lambert's 0.96 * 0.5 / pi by the gain of 3.06, and a rough surface's
    // faint highlight on top of it.
    let diffuse = shown(0.96 * 0.5 / std::f64::consts::PI * 3.06);
    assert!(
        front >= diffuse && front <= diffuse + 6,
        "{front} {diffuse}"
    );
}

#[test]
fn a_model_reaching_behind_the_eye_is_cut_not_broken() {
    let model = square(json!({"doubleSided": true}));
    let mut close = view(0.2);
    close.eye.lens = Lens::Perspective { fov: FRAC_PI_4 };
    close.place = Affine([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, -0.5],
        [0.0, 8.0, 0.0, 0.0],
    ]);
    let picture = draw(&model, &close);
    assert!(picture.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
}
