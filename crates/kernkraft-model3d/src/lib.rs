// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! 3-D geometry, a camera and a software renderer (depth buffer, smooth
//! normals, four samples a pixel).
//!
//! Model space has x to the right, y down and z towards the viewer, so a flat
//! shape lies in the z = 0 plane with its usual page coordinates.

mod affine;
mod bevel;
mod bevelled;
mod camera;
mod error;
mod extrude;
mod gltf;
mod light;
mod material;
mod math;
mod mesh;
mod model;
mod offset;
mod pbr;
mod pose;
mod preset;
mod render;
mod texture;

pub use affine::{slerp, Affine};
pub use bevel::Bevel;
pub use bevelled::{bevelled, TopBevel};
pub use camera::{Camera, Projected, Projection};
pub use error::Error;
pub use extrude::{extrude, OutlinePoint};
pub use gltf::{read_glb, ModelLimits};
pub use light::{LightRig, Rig, RigLight};
pub use material::{Material, Rgba, Surface};
pub use math::{Rotation, Vec3};
pub use mesh::Mesh;
pub use model::{
    AlphaMode, Animation, Bitmap, Channel, Interpolation, Model, MorphTarget, Node, NodeTransform,
    PbrMaterial, Primitive, Property, Skin, Texture, TextureRef, Wrap,
};
pub use offset::{bevel_width, offset, Outlines};
pub use pbr::{reach, render, Eye, Lens, Lighting, ModelLight, ModelView};
pub use pose::{Posed, PosedPrimitive};
pub use preset::{camera_rotation, eye_distance, PresetCamera, PresetView};
pub use render::{lit, Canvas, MAX_PIXELS};
