// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The model from the asset's JSON, with every index checked.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::Arc;

use image::{ImageFormat, ImageReader, Limits};
use kernkraft_fs::Progress;

use super::data::{data_uri, Buffers, Numbers};
use super::{json, ModelLimits};
use crate::model::{
    AlphaMode, Animation, Bitmap, Channel, Interpolation, Model, MorphTarget, Node, NodeTransform,
    PbrMaterial, Primitive, Property, Skin, Texture, TextureRef, Wrap,
};
use crate::{Affine, Error, Vec3};

/// Primitive modes (3.7.2.1); 4 is the default.
const TRIANGLES: u32 = 4;
const TRIANGLE_STRIP: u32 = 5;
const TRIANGLE_FAN: u32 = 6;
/// Sampler values (3.8.4).
const CLAMP_TO_EDGE: u32 = 33071;
const MIRRORED_REPEAT: u32 = 33648;
const NEAREST: u32 = 9728;
/// Bytes of one texel.
const TEXEL: u64 = 4;
/// Texture coordinate sets Kern reads.
const UV_SETS: usize = 2;

fn vec3(v: &[f64]) -> Vec3 {
    Vec3::new(v[0], v[1], v[2])
}

/// The rows of a matrix stored by column.
fn affine(m: &[f64]) -> Affine {
    Affine(std::array::from_fn(|r| {
        std::array::from_fn(|c| m[c * 4 + r])
    }))
}

fn unit_quaternion(q: [f64; 4]) -> Result<[f64; 4], Error> {
    let length = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    if !(length > 0.0 && length.is_finite()) {
        return Err(Error::Model("a rotation is not a quaternion"));
    }
    Ok(q.map(|v| v / length))
}

struct Builder<'a> {
    root: &'a json::Root,
    buffers: Buffers<'a>,
    limits: &'a ModelLimits,
    progress: &'a dyn Progress,
    problems: Vec<String>,
    vertices: usize,
    triangles: usize,
    values: usize,
}

impl Builder<'_> {
    fn report(&mut self, what: &str) {
        if !self.problems.iter().any(|p| p == what) {
            self.problems.push(what.to_owned());
        }
    }

    /// An accessor of `count` elements of `width` numbers each.
    fn exact(&self, index: usize, width: usize, count: usize) -> Result<Numbers, Error> {
        let numbers = self.buffers.accessor(index, count)?;
        if numbers.width != width || numbers.values.len() != width * count {
            return Err(Error::Model("an accessor has the wrong size"));
        }
        Ok(numbers)
    }

    fn vectors(&self, index: usize, count: usize) -> Result<Vec<Vec3>, Error> {
        Ok(self.exact(index, 3, count)?.elements().map(vec3).collect())
    }

    /// Fails once the read has been cancelled.
    fn go_on(&self) -> Result<(), Error> {
        if self.progress.is_cancelled() {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    fn primitive(
        &mut self,
        primitive: &json::Primitive,
        weights: &[f64],
    ) -> Result<Option<Primitive>, Error> {
        self.go_on()?;
        let mode = primitive.mode.unwrap_or(TRIANGLES);
        if !matches!(mode, TRIANGLES | TRIANGLE_STRIP | TRIANGLE_FAN) {
            self.report("the model's points and lines are not drawn");
            return Ok(None);
        }
        let attribute = |name: &str| primitive.attributes.get(name).copied();
        let Some(position) = attribute("POSITION") else {
            return Ok(None);
        };
        let remaining = self.limits.vertices - self.vertices;
        let positions = self.buffers.accessor(position, remaining)?;
        if positions.width != 3 {
            return Err(Error::Model("a position is not three numbers"));
        }
        let positions: Vec<Vec3> = positions.elements().map(vec3).collect();
        let count = positions.len();
        self.vertices += count;
        let mut out = Primitive {
            material: primitive.material,
            default_weights: weights.to_vec(),
            ..Primitive::default()
        };
        if let Some(index) = attribute("NORMAL") {
            out.normals = self.vectors(index, count)?;
        }
        for (set, uvs) in out.uvs.iter_mut().enumerate() {
            if let Some(index) = attribute(&format!("TEXCOORD_{set}")) {
                *uvs = self
                    .exact(index, 2, count)?
                    .elements()
                    .map(|v| [v[0], v[1]])
                    .collect();
            }
        }
        if let Some(index) = attribute("COLOR_0") {
            let colours = self.buffers.accessor(index, count)?;
            if !(colours.width == 3 || colours.width == 4)
                || colours.values.len() != colours.width * count
            {
                return Err(Error::Model("a vertex colour is not three or four numbers"));
            }
            out.colours = colours
                .elements()
                .map(|c| [c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.0)])
                .collect();
        }
        if let (Some(joints), Some(shares)) = (attribute("JOINTS_0"), attribute("WEIGHTS_0")) {
            out.joints = self
                .exact(joints, 4, count)?
                .elements()
                .map(|j| std::array::from_fn(|i| j[i] as u16))
                .collect();
            out.weights = self
                .exact(shares, 4, count)?
                .elements()
                .map(|w| [w[0], w[1], w[2], w[3]])
                .collect();
        }
        // Each target is a vertex's worth again, and each primitive holds its
        // own copy of the mesh's weights. Both may be zeros that no buffer
        // backs, so the file stays small while they grow.
        let held = primitive
            .targets
            .len()
            .checked_mul(count)
            .and_then(|n| n.checked_add(weights.len()))
            .filter(|&n| n <= self.limits.vertices - self.vertices)
            .ok_or(Error::TooLarge("the morph targets"))?;
        self.vertices += held;
        for target in &primitive.targets {
            out.targets.push(self.target(target, count)?);
        }
        let order: Vec<u32> = match primitive.indices {
            Some(index) => {
                let most = 3 * (self.limits.triangles - self.triangles) + 2;
                let numbers = self.buffers.accessor(index, most)?;
                if numbers.width != 1 {
                    return Err(Error::Model("indices are not single numbers"));
                }
                numbers
                    .values
                    .iter()
                    .map(|&v| {
                        if v >= 0.0 && v < count as f64 {
                            Ok(v as u32)
                        } else {
                            Err(Error::IndexOutOfRange("a vertex index"))
                        }
                    })
                    .collect::<Result<_, _>>()?
            }
            None => (0..count as u32).collect(),
        };
        out.positions = positions;
        out.triangles = triangles(mode, &order);
        self.triangles += out.triangles.len();
        if self.triangles > self.limits.triangles {
            return Err(Error::TooLarge("the triangles"));
        }
        if out.normals.is_empty() {
            out = self.flat(out)?;
        }
        Ok(Some(out))
    }

    fn target(
        &mut self,
        target: &BTreeMap<String, usize>,
        count: usize,
    ) -> Result<MorphTarget, Error> {
        let mut out = MorphTarget::default();
        if let Some(&index) = target.get("POSITION") {
            out.positions = self.vectors(index, count)?;
        }
        if let Some(&index) = target.get("NORMAL") {
            out.normals = self.vectors(index, count)?;
        }
        Ok(out)
    }

    /// A primitive with no normals is shaded flat (3.7.2.1): each triangle
    /// gets its own corners and the normal of its face.
    fn flat(&mut self, from: Primitive) -> Result<Primitive, Error> {
        let corners: Vec<usize> = from
            .triangles
            .iter()
            .flat_map(|t| t.map(|i| i as usize))
            .collect();
        self.vertices += corners.len().saturating_sub(from.positions.len());
        if self.vertices > self.limits.vertices {
            return Err(Error::TooLarge("the vertices"));
        }
        fn spread<T: Copy>(values: &[T], corners: &[usize]) -> Vec<T> {
            if values.is_empty() {
                return Vec::new();
            }
            corners.iter().map(|&i| values[i]).collect()
        }
        let positions = spread(&from.positions, &corners);
        let normals = positions
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [(p[1] - p[0]).cross(p[2] - p[0]).normalised(); 3])
            .collect();
        Ok(Primitive {
            normals,
            uvs: std::array::from_fn(|i| spread(&from.uvs[i], &corners)),
            colours: spread(&from.colours, &corners),
            joints: spread(&from.joints, &corners),
            weights: spread(&from.weights, &corners),
            triangles: (0..positions.len() as u32)
                .step_by(3)
                .map(|i| [i, i + 1, i + 2])
                .collect(),
            targets: from
                .targets
                .iter()
                .map(|t| MorphTarget {
                    positions: spread(&t.positions, &corners),
                    normals: Vec::new(),
                })
                .collect(),
            positions,
            ..from
        })
    }

    fn texture_ref(
        &mut self,
        info: Option<&json::TextureInfo>,
    ) -> Result<Option<TextureRef>, Error> {
        let Some(info) = info else {
            return Ok(None);
        };
        if info.index >= self.root.textures.len() {
            return Err(Error::IndexOutOfRange("a texture"));
        }
        if info.tex_coord >= UV_SETS {
            self.report("a texture uses a third set of coordinates and is not drawn");
            return Ok(None);
        }
        Ok(Some(TextureRef {
            texture: info.index,
            set: info.tex_coord,
        }))
    }

    fn material(&mut self, material: &json::Material) -> Result<PbrMaterial, Error> {
        let pbr = &material.pbr_metallic_roughness;
        let standard = PbrMaterial::default();
        Ok(PbrMaterial {
            base: pbr.base_color_factor.unwrap_or(standard.base),
            base_texture: self.texture_ref(pbr.base_color_texture.as_ref())?,
            metallic: pbr.metallic_factor.unwrap_or(standard.metallic),
            roughness: pbr.roughness_factor.unwrap_or(standard.roughness),
            metal_rough_texture: self.texture_ref(pbr.metallic_roughness_texture.as_ref())?,
            normal_texture: self.texture_ref(material.normal_texture.as_ref())?,
            normal_scale: material
                .normal_texture
                .as_ref()
                .and_then(|t| t.scale)
                .unwrap_or(standard.normal_scale),
            occlusion_texture: self.texture_ref(material.occlusion_texture.as_ref())?,
            occlusion_strength: material
                .occlusion_texture
                .as_ref()
                .and_then(|t| t.strength)
                .unwrap_or(standard.occlusion_strength),
            emissive: material.emissive_factor.unwrap_or(standard.emissive),
            emissive_texture: self.texture_ref(material.emissive_texture.as_ref())?,
            alpha_mode: match material.alpha_mode.as_deref() {
                Some("MASK") => AlphaMode::Mask,
                Some("BLEND") => AlphaMode::Blend,
                Some("OPAQUE") | None => AlphaMode::Opaque,
                Some(_) => return Err(Error::Model("a material has an unknown alpha mode")),
            },
            alpha_cutoff: material.alpha_cutoff.unwrap_or(standard.alpha_cutoff),
            double_sided: material.double_sided,
        })
    }

    /// A PNG or JPEG picture from inside the file, decoded within what is left
    /// of the texture budget.
    fn picture(&self, index: usize, left: u64) -> Result<Bitmap, Error> {
        let image = self
            .root
            .images
            .get(index)
            .ok_or(Error::IndexOutOfRange("an image"))?;
        let bytes = match (&image.uri, image.buffer_view) {
            (Some(uri), _) => data_uri(uri)?,
            (None, Some(view)) => self.buffers.view(view)?.0.to_vec(),
            (None, None) => return Err(Error::Model("an image has no data")),
        };
        let failed = |e: image::ImageError| Error::Image(e.to_string());
        let mut reader = ImageReader::new(Cursor::new(bytes));
        reader = reader
            .with_guessed_format()
            .map_err(|e| Error::Image(e.to_string()))?;
        if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)) {
            return Err(Error::Model("a texture is neither PNG nor JPEG"));
        }
        let mut limits = Limits::default();
        limits.max_alloc = Some(left.saturating_mul(TEXEL));
        reader.limits(limits);
        let decoded = reader.decode().map_err(failed)?.into_rgba8();
        let (width, height) = decoded.dimensions();
        if u64::from(width) * u64::from(height) > left {
            return Err(Error::TooLarge("the textures"));
        }
        Ok(Bitmap {
            width,
            height,
            rgba: decoded.into_raw(),
        })
    }

    /// Every texture; a picture shared by several is decoded once.
    fn textures(&mut self) -> Result<Vec<Texture>, Error> {
        let mut pictures: BTreeMap<usize, Arc<Bitmap>> = BTreeMap::new();
        let mut left = self.limits.texture_pixels;
        let mut out = Vec::with_capacity(self.root.textures.len());
        for texture in &self.root.textures {
            let image = match texture.source {
                Some(index) => match pictures.get(&index) {
                    Some(known) => Arc::clone(known),
                    None => {
                        let picture = Arc::new(self.picture(index, left)?);
                        left -= u64::from(picture.width) * u64::from(picture.height);
                        pictures.insert(index, Arc::clone(&picture));
                        picture
                    }
                },
                None => {
                    self.report("a texture in an unknown format is not drawn");
                    Arc::new(Bitmap {
                        width: 1,
                        height: 1,
                        rgba: vec![u8::MAX; TEXEL as usize],
                    })
                }
            };
            let sampler = match texture.sampler {
                Some(index) => Some(
                    self.root
                        .samplers
                        .get(index)
                        .ok_or(Error::IndexOutOfRange("a sampler"))?,
                ),
                None => None,
            };
            let wrap = |mode: Option<u32>| match mode {
                Some(CLAMP_TO_EDGE) => Wrap::Clamp,
                Some(MIRRORED_REPEAT) => Wrap::Mirror,
                _ => Wrap::Repeat,
            };
            out.push(Texture {
                image,
                wrap: [
                    wrap(sampler.and_then(|s| s.wrap_s)),
                    wrap(sampler.and_then(|s| s.wrap_t)),
                ],
                nearest: sampler.and_then(|s| s.mag_filter) == Some(NEAREST),
            });
        }
        Ok(out)
    }

    fn nodes(&self) -> Result<Vec<Node>, Error> {
        let count = self.root.nodes.len();
        if count > self.limits.nodes {
            return Err(Error::TooLarge("the nodes"));
        }
        self.root
            .nodes
            .iter()
            .map(|node| {
                if node.children.iter().any(|&c| c >= count) {
                    return Err(Error::IndexOutOfRange("a child node"));
                }
                if node.mesh.is_some_and(|m| m >= self.root.meshes.len()) {
                    return Err(Error::IndexOutOfRange("a mesh"));
                }
                if node.skin.is_some_and(|s| s >= self.root.skins.len()) {
                    return Err(Error::IndexOutOfRange("a skin"));
                }
                let transform = match node.matrix {
                    Some(m) => NodeTransform::Matrix(affine(&m)),
                    None => NodeTransform::Parts {
                        translation: node.translation.map_or_else(Vec3::default, |t| vec3(&t)),
                        rotation: unit_quaternion(node.rotation.unwrap_or([0.0, 0.0, 0.0, 1.0]))?,
                        scale: node.scale.map_or(Vec3::new(1.0, 1.0, 1.0), |s| vec3(&s)),
                    },
                };
                Ok(Node {
                    children: node.children.clone(),
                    mesh: node.mesh,
                    skin: node.skin,
                    transform,
                    weights: node.weights.clone(),
                })
            })
            .collect()
    }

    fn skins(&self) -> Result<Vec<Skin>, Error> {
        self.root
            .skins
            .iter()
            .map(|skin| {
                if skin.joints.iter().any(|&j| j >= self.root.nodes.len()) {
                    return Err(Error::IndexOutOfRange("a joint"));
                }
                let inverse_bind = match skin.inverse_bind_matrices {
                    Some(index) => {
                        let numbers = self.buffers.accessor(index, self.limits.nodes)?;
                        if numbers.width != 16 || numbers.values.len() < 16 * skin.joints.len() {
                            return Err(Error::Model("a skin has too few matrices"));
                        }
                        numbers
                            .elements()
                            .take(skin.joints.len())
                            .map(affine)
                            .collect()
                    }
                    None => vec![Affine::IDENTITY; skin.joints.len()],
                };
                Ok(Skin {
                    joints: skin.joints.clone(),
                    inverse_bind,
                })
            })
            .collect()
    }

    /// The number of morph targets of the mesh a node shows.
    fn targets_of(&self, node: usize) -> usize {
        self.root
            .nodes
            .get(node)
            .and_then(|n| n.mesh)
            .and_then(|m| self.root.meshes.get(m))
            .and_then(|m| m.primitives.first())
            .map_or(0, |p| p.targets.len())
    }

    fn animation(&mut self, animation: &json::Animation) -> Result<Animation, Error> {
        let mut channels = Vec::new();
        let mut duration = 0.0_f64;
        for channel in &animation.channels {
            let Some(node) = channel.target.node else {
                continue;
            };
            if node >= self.root.nodes.len() {
                return Err(Error::IndexOutOfRange("an animated node"));
            }
            let (property, width) = match channel.target.path.as_str() {
                "translation" => (Property::Translation, 3),
                "rotation" => (Property::Rotation, 4),
                "scale" => (Property::Scale, 3),
                "weights" => (Property::Weights, self.targets_of(node)),
                _ => continue,
            };
            if width == 0 {
                continue;
            }
            let sampler = animation
                .samplers
                .get(channel.sampler)
                .ok_or(Error::IndexOutOfRange("an animation sampler"))?;
            let interpolation = match sampler.interpolation.as_deref() {
                Some("STEP") => Interpolation::Step,
                Some("CUBICSPLINE") => Interpolation::Cubic,
                Some("LINEAR") | None => Interpolation::Linear,
                Some(_) => return Err(Error::Model("an animation has an unknown interpolation")),
            };
            let budget = self.limits.animation_values - self.values;
            // Checked before reading: an accessor with no data is as large
            // as it says it is.
            let (_, width_of_time) = self.buffers.declared(sampler.input)?;
            if width_of_time != 1 {
                return Err(Error::Model("an animation's times do not rise"));
            }
            let times = self.buffers.accessor(sampler.input, budget)?;
            if times.values.first().is_none_or(|&t| t < 0.0)
                || times.values.windows(2).any(|w| w[1] <= w[0])
            {
                return Err(Error::Model("an animation's times do not rise"));
            }
            let times = times.values;
            let per_key = if interpolation == Interpolation::Cubic {
                3
            } else {
                1
            };
            let wanted = times
                .len()
                .checked_mul(per_key * width)
                .ok_or(Error::TooLarge("an animation"))?;
            if wanted.checked_add(times.len()).is_none_or(|n| n > budget) {
                return Err(Error::TooLarge("the animations"));
            }
            let (count, each) = self.buffers.declared(sampler.output)?;
            if count.checked_mul(each) != Some(wanted) {
                return Err(Error::Model("an animation's values do not match its times"));
            }
            let output = self.buffers.accessor(sampler.output, wanted)?;
            if output.values.len() != wanted {
                return Err(Error::Model("an animation's values do not match its times"));
            }
            self.values += wanted + times.len();
            duration = duration.max(times.last().copied().unwrap_or(0.0));
            channels.push(Channel {
                node,
                property,
                interpolation,
                times,
                values: output.values,
                width,
            });
        }
        Ok(Animation {
            name: animation.name.clone().unwrap_or_default(),
            duration,
            channels,
        })
    }
}

/// Triangles from the corners in `order` (3.7.2.1).
fn triangles(mode: u32, order: &[u32]) -> Vec<[u32; 3]> {
    match mode {
        TRIANGLE_STRIP => order
            .windows(3)
            .enumerate()
            .map(|(i, w)| [w[0], w[1 + i % 2], w[2 - i % 2]])
            .collect(),
        TRIANGLE_FAN => order
            .windows(2)
            .skip(1)
            .map(|w| [w[0], w[1], order[0]])
            .collect(),
        _ => order.as_chunks::<3>().0.to_vec(),
    }
}

/// Each node may have one parent and the parents may not loop (3.5.2).
fn check_tree(nodes: &[Node]) -> Result<(), Error> {
    let mut parent = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        for &child in &node.children {
            if parent[child].replace(i).is_some() {
                return Err(Error::Model("a node has two parents"));
            }
        }
    }
    // With one parent each, a loop holds only nodes that no root reaches.
    let mut left: Vec<usize> = (0..nodes.len()).filter(|&i| parent[i].is_none()).collect();
    let mut reached = 0;
    while let Some(node) = left.pop() {
        reached += 1;
        left.extend(&nodes[node].children);
    }
    if reached != nodes.len() {
        return Err(Error::Model("the nodes form a loop"));
    }
    Ok(())
}

pub(super) fn model(
    root: &json::Root,
    binary: Option<&[u8]>,
    limits: &ModelLimits,
    progress: &dyn Progress,
) -> Result<Model, Error> {
    if !root.asset.version.starts_with("2.") {
        return Err(Error::Model("only glTF version 2 can be read"));
    }
    if let Some(name) = root.extensions_required.first() {
        return Err(Error::Unsupported(name.clone()));
    }
    let mut builder = Builder {
        root,
        buffers: Buffers::new(root, binary)?,
        limits,
        progress,
        problems: Vec::new(),
        vertices: 0,
        triangles: 0,
        values: 0,
    };
    for name in &root.extensions_used {
        builder.report(&format!("the model's {name} extension is not drawn"));
    }
    let nodes = builder.nodes()?;
    check_tree(&nodes)?;
    let roots = match root.scenes.get(root.scene.unwrap_or(0)) {
        Some(scene) => scene.nodes.clone(),
        None if root.scene.is_some() => return Err(Error::IndexOutOfRange("a scene")),
        None => {
            let children: std::collections::BTreeSet<usize> = nodes
                .iter()
                .flat_map(|n| n.children.iter().copied())
                .collect();
            (0..nodes.len()).filter(|i| !children.contains(i)).collect()
        }
    };
    if roots.iter().any(|&r| r >= nodes.len()) {
        return Err(Error::IndexOutOfRange("a root node"));
    }
    let mut meshes = Vec::with_capacity(root.meshes.len());
    for mesh in &root.meshes {
        let mut primitives = Vec::with_capacity(mesh.primitives.len());
        for primitive in &mesh.primitives {
            if primitive
                .material
                .is_some_and(|m| m >= root.materials.len())
            {
                return Err(Error::IndexOutOfRange("a material"));
            }
            primitives.extend(builder.primitive(primitive, &mesh.weights)?);
        }
        meshes.push(primitives);
    }
    // A pose copies a mesh once for each node that shows it, and a skinned
    // node lists its joints again.
    let (mut vertices, mut triangles) = (0usize, 0usize);
    for node in &nodes {
        let primitives: &[Primitive] = node
            .mesh
            .and_then(|m| meshes.get(m))
            .map_or(&[], Vec::as_slice);
        for primitive in primitives {
            vertices = vertices.saturating_add(primitive.positions.len());
            triangles = triangles.saturating_add(primitive.triangles.len());
        }
        let joints = node
            .skin
            .and_then(|s| root.skins.get(s))
            .map_or(0, |s| s.joints.len());
        vertices = vertices.saturating_add(joints);
    }
    if vertices > limits.vertices || triangles > limits.triangles {
        return Err(Error::TooLarge("the model's nodes together"));
    }
    let materials = root
        .materials
        .iter()
        .map(|m| builder.material(m))
        .collect::<Result<_, _>>()?;
    let textures = builder.textures()?;
    let skins = builder.skins()?;
    let animations = root
        .animations
        .iter()
        .map(|a| builder.animation(a))
        .collect::<Result<_, _>>()?;
    Ok(Model {
        nodes,
        roots,
        meshes,
        materials,
        textures,
        skins,
        animations,
        problems: builder.problems,
    })
}
