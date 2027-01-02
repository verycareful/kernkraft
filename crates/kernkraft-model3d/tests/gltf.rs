// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading binary glTF: sample models written by hand.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{floats, glb, triangle};
use kernkraft_fs::NoProgress;
use kernkraft_model3d::{read_glb, AlphaMode, Error, Model, ModelLimits, Vec3};
use serde_json::json;

fn read(bytes: &[u8]) -> Result<Model, Error> {
    read_glb(bytes, &ModelLimits::default(), &NoProgress)
}

#[test]
fn a_triangle_is_read_and_shaded_flat() {
    let (asset, bin) = triangle([0, 1, 2]);
    let model = read(&glb(&asset, &bin)).unwrap();
    let primitive = &model.meshes[0][0];
    assert_eq!(primitive.triangles, [[0, 1, 2]]);
    assert_eq!(primitive.positions[1], Vec3::new(1.0, 0.0, 0.0));
    // Counter-clockwise seen from +z, so the face points there (3.7.2.1).
    assert_eq!(primitive.normals, [Vec3::new(0.0, 0.0, 1.0); 3]);
    assert!(model.problems.is_empty());
}

#[test]
fn an_outside_uri_is_refused() {
    let (mut asset, _) = triangle([0, 1, 2]);
    asset["buffers"] = json!([{"byteLength": 42, "uri": "model.bin"}]);
    assert_eq!(read(&glb(&asset, &[])), Err(Error::OutsideFile));

    let (mut asset, bin) = triangle([0, 1, 2]);
    asset["images"] = json!([{"uri": "https://example.invalid/skin.png"}]);
    asset["textures"] = json!([{"source": 0}]);
    assert_eq!(read(&glb(&asset, &bin)), Err(Error::OutsideFile));
}

#[test]
fn a_buffer_inside_a_data_uri_is_read() {
    let (mut asset, _) = triangle([2, 1, 0]);
    // The 42 bytes of the triangle, in base64.
    asset["buffers"] = json!([{"byteLength": 42, "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAgABAAAA"}]);
    let model = read(&glb(&asset, &[])).unwrap();
    // The third vertex comes first; flat shading then numbers the corners.
    assert_eq!(model.meshes[0][0].positions[0], Vec3::new(0.0, 1.0, 0.0));
}

#[test]
fn indices_out_of_range_are_an_error() {
    let (asset, bin) = triangle([0, 1, 3]);
    assert_eq!(
        read(&glb(&asset, &bin)),
        Err(Error::IndexOutOfRange("a vertex index"))
    );
    let (mut asset, bin) = triangle([0, 1, 2]);
    asset["meshes"][0]["primitives"][0]["material"] = json!(0);
    assert_eq!(
        read(&glb(&asset, &bin)),
        Err(Error::IndexOutOfRange("a material"))
    );
    let (mut asset, bin) = triangle([0, 1, 2]);
    asset["nodes"] = json!([{"children": [1]}]);
    assert_eq!(
        read(&glb(&asset, &bin)),
        Err(Error::IndexOutOfRange("a child node"))
    );
    let (mut asset, bin) = triangle([0, 1, 2]);
    asset["accessors"][0]["count"] = json!(4);
    assert_eq!(read(&glb(&asset, &bin)), Err(Error::Truncated));
}

#[test]
fn nodes_that_form_a_loop_are_refused() {
    let (mut asset, bin) = triangle([0, 1, 2]);
    asset["nodes"] = json!([{"mesh": 0}, {"children": [2]}, {"children": [1]}]);
    assert_eq!(
        read(&glb(&asset, &bin)),
        Err(Error::Model("the nodes form a loop"))
    );
}

#[test]
fn a_required_extension_is_refused_and_an_optional_one_reported() {
    let (mut asset, bin) = triangle([0, 1, 2]);
    asset["extensionsUsed"] = json!(["KHR_materials_sheen"]);
    let model = read(&glb(&asset, &bin)).unwrap();
    assert_eq!(model.problems.len(), 1);
    asset["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]);
    assert_eq!(
        read(&glb(&asset, &bin)),
        Err(Error::Unsupported("KHR_draco_mesh_compression".to_owned()))
    );
}

#[test]
fn strips_and_fans_become_triangles() {
    let mut bin = floats(&[0.0; 12]);
    bin.extend([0_u8, 1, 2, 3]);
    let mut asset = json!({
        "asset": {"version": "2.0"},
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 0}, "indices": 1, "mode": 5}]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5121, "count": 4, "type": "SCALAR"}
        ],
        "bufferViews": [{"buffer": 0, "byteLength": 48}, {"buffer": 0, "byteOffset": 48, "byteLength": 4}],
        "buffers": [{"byteLength": 52}]
    });
    let strip = read(&glb(&asset, &bin)).unwrap();
    // 3.7.2.1: {i, i+(1+i%2), i+(2-i%2)}.
    assert_eq!(strip.meshes[0][0].triangles, [[0, 1, 2], [1, 3, 2]]);
    asset["meshes"][0]["primitives"][0]["mode"] = json!(6);
    let fan = read(&glb(&asset, &bin)).unwrap();
    assert_eq!(fan.meshes[0][0].triangles, [[1, 2, 0], [2, 3, 0]]);
}

#[test]
fn a_sparse_accessor_replaces_only_what_it_names() {
    let (mut asset, mut bin) = triangle([0, 1, 2]);
    bin.resize(44, 0);
    // Vertex 2 becomes (0, 5, 0).
    bin.extend(2_u32.to_le_bytes());
    bin.extend(floats(&[0.0, 5.0, 0.0]));
    asset["accessors"][0]["sparse"] = json!({
        "count": 1,
        "indices": {"bufferView": 2, "componentType": 5125},
        "values": {"bufferView": 3}
    });
    asset["bufferViews"] = json!([
        {"buffer": 0, "byteLength": 36},
        {"buffer": 0, "byteOffset": 36, "byteLength": 6},
        {"buffer": 0, "byteOffset": 44, "byteLength": 4},
        {"buffer": 0, "byteOffset": 48, "byteLength": 12}
    ]);
    asset["buffers"] = json!([{"byteLength": 60}]);
    let model = read(&glb(&asset, &bin)).unwrap();
    assert_eq!(model.meshes[0][0].positions[2], Vec3::new(0.0, 5.0, 0.0));
    assert_eq!(model.meshes[0][0].positions[1], Vec3::new(1.0, 0.0, 0.0));
}

#[test]
fn a_material_and_its_texture_are_read() {
    let (mut asset, mut bin) = triangle([0, 1, 2]);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 1, image::Rgba([10, 20, 30, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    bin.resize(44, 0);
    bin.extend(&png);
    asset["bufferViews"].as_array_mut().unwrap().push(json!(
        {"buffer": 0, "byteOffset": 44, "byteLength": png.len()}
    ));
    asset["buffers"] = json!([{"byteLength": bin.len()}]);
    asset["images"] = json!([{"bufferView": 2, "mimeType": "image/png"}]);
    asset["samplers"] = json!([{"wrapS": 33071, "magFilter": 9728}]);
    asset["textures"] = json!([{"source": 0, "sampler": 0}]);
    asset["materials"] = json!([{
        "pbrMetallicRoughness": {"baseColorFactor": [0.5, 0.25, 1.0, 1.0], "baseColorTexture": {"index": 0}},
        "alphaMode": "MASK",
        "doubleSided": true
    }]);
    asset["meshes"][0]["primitives"][0]["material"] = json!(0);
    let model = read(&glb(&asset, &bin)).unwrap();
    let material = &model.materials[0];
    assert_eq!(material.base, [0.5, 0.25, 1.0, 1.0]);
    // The defaults of 3.9.
    assert_eq!((material.metallic, material.roughness), (1.0, 1.0));
    assert_eq!(material.alpha_mode, AlphaMode::Mask);
    assert!(material.double_sided);
    let texture = &model.textures[0];
    assert_eq!((texture.image.width, texture.image.height), (2, 1));
    assert_eq!(texture.image.rgba[..4], [10, 20, 30, 255]);
    assert!(texture.nearest);
}

#[test]
fn limits_are_kept() {
    let (asset, bin) = triangle([0, 1, 2]);
    let bytes = glb(&asset, &bin);
    let limits = ModelLimits {
        vertices: 2,
        ..ModelLimits::default()
    };
    assert_eq!(
        read_glb(&bytes, &limits, &NoProgress),
        Err(Error::TooLarge("an accessor"))
    );
    let limits = ModelLimits {
        file_bytes: bytes.len() - 1,
        ..ModelLimits::default()
    };
    assert_eq!(
        read_glb(&bytes, &limits, &NoProgress),
        Err(Error::TooLarge("the file"))
    );
}

#[test]
fn cut_and_altered_files_never_panic() {
    let (asset, bin) = triangle([0, 1, 2]);
    let bytes = glb(&asset, &bin);
    for end in 0..bytes.len() {
        assert!(read(&bytes[..end]).is_err());
    }
    for at in 0..bytes.len() {
        for value in [0_u8, 1, b'9', 0x7F, 0xFF] {
            let mut altered = bytes.clone();
            altered[at] = value;
            let _ = read(&altered);
        }
    }
    assert_eq!(read(b"PK\x03\x04"), Err(Error::NotGlb));
}

struct Cancelled;

impl kernkraft_fs::Progress for Cancelled {
    fn report(&self, _done: u64, _total: u64, _stage: &str) {}

    fn is_cancelled(&self) -> bool {
        true
    }
}

#[test]
fn a_cancelled_read_stops() {
    let read = read_glb(&[], &ModelLimits::default(), &Cancelled);
    assert_eq!(read.map(drop), Err(Error::Cancelled));
}
