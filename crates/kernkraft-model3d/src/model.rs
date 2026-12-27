// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A 3-D model as read from a glTF 2.0 file.

use std::sync::Arc;

use crate::{Affine, Vec3};

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub nodes: Vec<Node>,
    /// The nodes of the scene the file shows.
    pub roots: Vec<usize>,
    pub meshes: Vec<Vec<Primitive>>,
    pub materials: Vec<PbrMaterial>,
    pub textures: Vec<Texture>,
    pub skins: Vec<Skin>,
    pub animations: Vec<Animation>,
    /// What the file holds and Kern does not draw, in words for the user.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub transform: NodeTransform,
    /// Morph target weights; empty takes the mesh's.
    pub weights: Vec<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NodeTransform {
    Matrix(Affine),
    Parts {
        translation: Vec3,
        /// A unit quaternion, (x, y, z, w).
        rotation: [f64; 4],
        scale: Vec3,
    },
}

impl NodeTransform {
    pub fn affine(&self) -> Affine {
        match *self {
            Self::Matrix(m) => m,
            Self::Parts {
                translation,
                rotation,
                scale,
            } => Affine::translation(translation)
                .after(&Affine::rotation(rotation))
                .after(&Affine::scaling(scale)),
        }
    }
}

/// Triangles with one material. Every per-vertex list is empty or as long as
/// `positions`, and every index is inside it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Primitive {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Texture coordinate sets 0 and 1.
    pub uvs: [Vec<[f64; 2]>; 2],
    /// Linear RGBA.
    pub colours: Vec<[f64; 4]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f64; 4]>,
    pub triangles: Vec<[u32; 3]>,
    pub material: Option<usize>,
    pub targets: Vec<MorphTarget>,
    /// The mesh's own morph target weights.
    pub default_weights: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MorphTarget {
    /// Displacements; empty leaves that attribute as it is.
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlphaMode {
    #[default]
    Opaque,
    /// Cut away below the cutoff.
    Mask,
    Blend,
}

/// The metallic-roughness material of the glTF 2.0 specification (3.9).
/// Factors are linear.
#[derive(Debug, Clone, PartialEq)]
pub struct PbrMaterial {
    pub base: [f64; 4],
    pub base_texture: Option<TextureRef>,
    pub metallic: f64,
    pub roughness: f64,
    /// Roughness in green, metalness in blue.
    pub metal_rough_texture: Option<TextureRef>,
    pub normal_texture: Option<TextureRef>,
    pub normal_scale: f64,
    /// Shade of the ambient light, in red.
    pub occlusion_texture: Option<TextureRef>,
    pub occlusion_strength: f64,
    pub emissive: [f64; 3],
    pub emissive_texture: Option<TextureRef>,
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f64,
    pub double_sided: bool,
}

impl Default for PbrMaterial {
    /// The specification's default material.
    fn default() -> Self {
        Self {
            base: [1.0; 4],
            base_texture: None,
            metallic: 1.0,
            roughness: 1.0,
            metal_rough_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            occlusion_texture: None,
            occlusion_strength: 1.0,
            emissive: [0.0; 3],
            emissive_texture: None,
            alpha_mode: AlphaMode::Opaque,
            alpha_cutoff: 0.5,
            double_sided: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureRef {
    pub texture: usize,
    /// Which texture coordinate set: 0 or 1.
    pub set: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wrap {
    #[default]
    Repeat,
    Clamp,
    Mirror,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    pub image: Arc<Bitmap>,
    pub wrap: [Wrap; 2],
    /// Whether the nearest texel is taken, not a blend of four.
    pub nearest: bool,
}

/// Straight (not premultiplied) 8-bit RGBA, row by row from the top.
#[derive(Debug, PartialEq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    /// Node indices.
    pub joints: Vec<usize>,
    /// One for each joint.
    pub inverse_bind: Vec<Affine>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    pub name: String,
    /// Seconds from the start to the last key.
    pub duration: f64,
    pub channels: Vec<Channel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    Step,
    Linear,
    Cubic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Property {
    Translation,
    Rotation,
    Scale,
    Weights,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub node: usize,
    pub property: Property,
    pub interpolation: Interpolation,
    /// Seconds, rising.
    pub times: Vec<f64>,
    /// `width` numbers for each key, three times that for `Cubic`
    /// (in-tangent, value, out-tangent).
    pub values: Vec<f64>,
    pub width: usize,
}
