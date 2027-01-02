// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Small GLB files written by hand from the glTF 2.0 specification.

#![allow(dead_code)]

use serde_json::{json, Value};

/// A GLB file of `asset` and the binary chunk `bin`.
pub fn glb(asset: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = serde_json::to_vec(asset).unwrap_or_default();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut data = bin.to_vec();
    while !data.len().is_multiple_of(4) {
        data.push(0);
    }
    let mut chunks = Vec::new();
    for (kind, bytes) in [(0x4E4F_534A_u32, &text), (0x004E_4942, &data)] {
        if bytes.is_empty() {
            continue;
        }
        chunks.extend((bytes.len() as u32).to_le_bytes());
        chunks.extend(kind.to_le_bytes());
        chunks.extend(bytes);
    }
    let mut out = b"glTF".to_vec();
    out.extend(2_u32.to_le_bytes());
    out.extend((12 + chunks.len() as u32).to_le_bytes());
    out.extend(chunks);
    out
}

pub fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A triangle with its corners at the origin, (1, 0, 0) and (0, 1, 0),
/// indexed by `indices`.
pub fn triangle(indices: [u16; 3]) -> (Value, Vec<u8>) {
    let mut bin = floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    bin.extend(indices.iter().flat_map(|v| v.to_le_bytes()));
    let asset = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6}
        ],
        "buffers": [{"byteLength": 42}]
    });
    (asset, bin)
}
