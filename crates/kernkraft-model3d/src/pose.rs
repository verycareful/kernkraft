// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Where the vertices of a model are: its node transforms (glTF 2.0
//! specification, 3.5), skins (3.7.3), morph targets (3.7.2.2) and animations
//! (3.11).

use crate::model::{Channel, Interpolation, Model, NodeTransform, Primitive, Property};
use crate::{Affine, Vec3};

/// Below this angle's cosine gap, a slerp is a normalised straight blend
/// (the specification's own suggestion, appendix C).
const NEARLY_PARALLEL: f64 = 1e-6;

/// One primitive as it stands in the scene.
#[derive(Debug, Clone, PartialEq)]
pub struct PosedPrimitive {
    /// Where the unposed primitive is in `Model::meshes`.
    pub mesh: usize,
    pub primitive: usize,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// The transform turned the triangles inside out.
    pub mirrored: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Posed {
    pub primitives: Vec<PosedPrimitive>,
}

impl Posed {
    /// The corners of the box that holds every vertex.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut points = self.primitives.iter().flat_map(|p| &p.positions);
        let first = *points.next()?;
        Some(points.fold((first, first), |(low, high), p| {
            (
                Vec3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z)),
                Vec3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z)),
            )
        }))
    }
}

/// The key at or before `t`, and how far `t` is towards the next one.
fn key(times: &[f64], t: f64) -> (usize, f64) {
    let after = times.partition_point(|&k| k <= t);
    match after {
        0 => (0, 0.0),
        n if n >= times.len() => (times.len() - 1, 0.0),
        n => (n - 1, (t - times[n - 1]) / (times[n] - times[n - 1])),
    }
}

fn normalised(q: [f64; 4]) -> [f64; 4] {
    let length = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    if length > 0.0 {
        q.map(|v| v / length)
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

/// The shorter arc from one unit quaternion to another (appendix C).
fn slerp(a: [f64; 4], b: [f64; 4], u: f64) -> [f64; 4] {
    let mut dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let mut b = b;
    if dot < 0.0 {
        dot = -dot;
        b = b.map(|v| -v);
    }
    let (from, to) = if 1.0 - dot <= NEARLY_PARALLEL {
        (1.0 - u, u)
    } else {
        let angle = dot.min(1.0).acos();
        (
            ((1.0 - u) * angle).sin() / angle.sin(),
            (u * angle).sin() / angle.sin(),
        )
    };
    normalised(std::array::from_fn(|i| a[i] * from + b[i] * to))
}

impl Channel {
    /// The animated numbers at `t` seconds.
    pub fn sample(&self, t: f64) -> Vec<f64> {
        let (k, u) = key(&self.times, t);
        let width = self.width;
        let stride = if self.interpolation == Interpolation::Cubic {
            3 * width
        } else {
            width
        };
        // The value of a key; for a cubic it stands between the two tangents.
        let part = |k: usize, which: usize| -> &[f64] {
            let at = k * stride + which * width;
            self.values.get(at..at + width).unwrap_or_default()
        };
        let value = usize::from(self.interpolation == Interpolation::Cubic);
        let here = part(k, value);
        if u == 0.0 || self.interpolation == Interpolation::Step {
            return here.to_vec();
        }
        let next = part(k + 1, value);
        let out: Vec<f64> = match self.interpolation {
            Interpolation::Linear if self.property == Property::Rotation => {
                let q = |v: &[f64]| [v[0], v[1], v[2], v[3]];
                return slerp(q(here), q(next), u).to_vec();
            }
            Interpolation::Cubic => {
                let span = self.times[k + 1] - self.times[k];
                let (out_tangent, in_tangent) = (part(k, 2), part(k + 1, 0));
                let (u2, u3) = (u * u, u * u * u);
                (0..width)
                    .map(|i| {
                        (2.0 * u3 - 3.0 * u2 + 1.0) * here[i]
                            + span * (u3 - 2.0 * u2 + u) * out_tangent[i]
                            + (-2.0 * u3 + 3.0 * u2) * next[i]
                            + span * (u3 - u2) * in_tangent[i]
                    })
                    .collect()
            }
            _ => here
                .iter()
                .zip(next)
                .map(|(a, b)| a + (b - a) * u)
                .collect(),
        };
        if self.property == Property::Rotation {
            normalised([out[0], out[1], out[2], out[3]]).to_vec()
        } else {
            out
        }
    }
}

/// What an animation changes about one node.
#[derive(Debug, Default, Clone)]
struct Changed {
    translation: Option<Vec3>,
    rotation: Option<[f64; 4]>,
    scale: Option<Vec3>,
    weights: Option<Vec<f64>>,
}

impl Model {
    /// The scene at rest, or `seconds` into the animation numbered
    /// `animation`.
    pub fn pose(&self, animation: Option<(usize, f64)>) -> Posed {
        let mut changes = vec![Changed::default(); self.nodes.len()];
        if let Some((index, seconds)) = animation {
            for channel in self.animations.get(index).iter().flat_map(|a| &a.channels) {
                let v = channel.sample(seconds);
                let Some(change) = changes.get_mut(channel.node) else {
                    continue;
                };
                match (channel.property, v.as_slice()) {
                    (Property::Translation, &[x, y, z]) => {
                        change.translation = Some(Vec3::new(x, y, z));
                    }
                    (Property::Scale, &[x, y, z]) => change.scale = Some(Vec3::new(x, y, z)),
                    (Property::Rotation, &[x, y, z, w]) => change.rotation = Some([x, y, z, w]),
                    (Property::Weights, _) => change.weights = Some(v),
                    _ => {}
                }
            }
        }
        let mut world = vec![None; self.nodes.len()];
        let mut left: Vec<(usize, Affine)> =
            self.roots.iter().map(|&r| (r, Affine::IDENTITY)).collect();
        while let Some((index, parent)) = left.pop() {
            let Some(node) = self.nodes.get(index) else {
                continue;
            };
            let change = &changes[index];
            let local = match node.transform {
                NodeTransform::Parts {
                    translation,
                    rotation,
                    scale,
                } => NodeTransform::Parts {
                    translation: change.translation.unwrap_or(translation),
                    rotation: change.rotation.unwrap_or(rotation),
                    scale: change.scale.unwrap_or(scale),
                },
                matrix => matrix,
            };
            let here = parent.after(&local.affine());
            world[index] = Some(here);
            left.extend(node.children.iter().map(|&c| (c, here)));
        }
        let mut posed = Posed::default();
        for (index, node) in self.nodes.iter().enumerate() {
            let (Some(place), Some(mesh)) = (world[index], node.mesh) else {
                continue;
            };
            let joints: Option<Vec<Affine>> =
                node.skin.and_then(|s| self.skins.get(s)).map(|skin| {
                    skin.joints
                        .iter()
                        .zip(&skin.inverse_bind)
                        .map(|(&j, bind)| {
                            world
                                .get(j)
                                .copied()
                                .flatten()
                                .unwrap_or_default()
                                .after(bind)
                        })
                        .collect()
                });
            let weights = changes[index]
                .weights
                .as_deref()
                .or((!node.weights.is_empty()).then_some(node.weights.as_slice()));
            for (number, primitive) in self.meshes.get(mesh).into_iter().flatten().enumerate() {
                posed.primitives.push(place_primitive(
                    primitive,
                    weights.unwrap_or(&primitive.default_weights),
                    place,
                    joints.as_deref(),
                    (mesh, number),
                ));
            }
        }
        posed
    }
}

fn place_primitive(
    primitive: &Primitive,
    weights: &[f64],
    place: Affine,
    joints: Option<&[Affine]>,
    (mesh, number): (usize, usize),
) -> PosedPrimitive {
    let mut positions = primitive.positions.clone();
    let mut normals = primitive.normals.clone();
    for (target, &weight) in primitive.targets.iter().zip(weights) {
        if weight == 0.0 {
            continue;
        }
        for (p, d) in positions.iter_mut().zip(&target.positions) {
            *p = *p + *d * weight;
        }
        for (n, d) in normals.iter_mut().zip(&target.normals) {
            *n = *n + *d * weight;
        }
    }
    // A skinned mesh is placed by its joints alone (3.7.3.3).
    let skinned = joints.filter(|j| !j.is_empty() && !primitive.joints.is_empty());
    let mirrored = match skinned {
        Some(joints) => {
            for (i, p) in positions.iter_mut().enumerate() {
                let (index, share) = (primitive.joints[i], primitive.weights[i]);
                let mut blend = Affine([[0.0; 4]; 3]);
                for (&j, s) in index.iter().zip(share) {
                    if let Some(joint) = joints.get(usize::from(j)) {
                        for (row, from) in blend.0.iter_mut().zip(&joint.0) {
                            for (total, v) in row.iter_mut().zip(from) {
                                *total += v * s;
                            }
                        }
                    }
                }
                *p = blend.point(*p);
                if let Some(n) = normals.get_mut(i) {
                    *n = blend.normals().direction(*n).normalised();
                }
            }
            false
        }
        None => {
            let turn = place.normals();
            for p in &mut positions {
                *p = place.point(*p);
            }
            for n in &mut normals {
                *n = turn.direction(*n).normalised();
            }
            place.mirrors()
        }
    };
    PosedPrimitive {
        mesh,
        primitive: number,
        positions,
        normals,
        mirrored,
    }
}
