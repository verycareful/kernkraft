// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A rasteriser for models with metallic-roughness materials (glTF 2.0
//! specification, 3.9 and appendix B), a depth buffer and four samples a
//! pixel.
//!
//! PowerPoint's renderer is not documented. The lights a slide names are used
//! as written; the two gains and the tone curve below were fitted to its
//! export of a coloured cube in four poses, with a mean error of 9 in 255.
//! Its environment reflections are not reproduced, and no light casts a
//! shadow.

use std::f64::consts::PI;

use crate::model::{AlphaMode, Model, PbrMaterial, Primitive, TextureRef};
use crate::render::{edge_of, span, SAMPLES};
use crate::texture::{to_linear, Mipmapped};
use crate::{Affine, Error, Posed, PosedPrimitive, Vec3, MAX_PIXELS};

/// What a light's physical strength is multiplied by before the tone curve.
const LIGHT_GAIN: f64 = 3.06;
/// The same for the ambient light.
const AMBIENT_GAIN: f64 = 5.35;
/// Reflectance head on of a surface that is no metal (appendix B).
const DIELECTRIC: f64 = 0.04;
/// Below this a highlight narrows to less than a sample and only flickers.
const LEAST_ROUGHNESS: f64 = 0.05;
/// What is nearer the eye than this share of the distance to what it looks at
/// is cut away.
const NEAR_SHARE: f64 = 1e-3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lens {
    Perspective {
        /// The vertical field of view, in radians.
        fov: f64,
    },
    Orthographic {
        /// The share of the viewport's height that one unit of length takes.
        unit: f64,
    },
}

/// Where the eye is, in the world's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    pub position: Vec3,
    pub up: Vec3,
    pub look_at: Vec3,
    pub lens: Lens,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModelLight {
    /// Candela, falling off with the square of the distance.
    Point {
        position: Vec3,
        colour: [f64; 3],
        intensity: f64,
    },
    /// A point light inside a cone of `angle` radians across, aimed at
    /// `look_at`.
    Spot {
        position: Vec3,
        look_at: Vec3,
        angle: f64,
        colour: [f64; 3],
        intensity: f64,
    },
    /// Lux, the same everywhere; `towards` points at the light.
    Directional {
        towards: Vec3,
        colour: [f64; 3],
        illuminance: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lighting {
    /// Colour times illuminance.
    pub ambient: [f64; 3],
    pub lights: Vec<ModelLight>,
}

/// How a posed model is seen.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelView {
    /// From the model's units to the world's.
    pub place: Affine,
    pub eye: Eye,
    pub lighting: Lighting,
    /// The side of the square viewport that holds the field of view, in
    /// canvas pixels.
    pub viewport: f64,
    /// Where what the eye looks at lands on the canvas.
    pub centre: [f64; 2],
}

/// The eye's own axes.
struct Basis {
    position: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    near: f64,
}

impl Basis {
    fn new(eye: &Eye) -> Option<Self> {
        let to = eye.look_at - eye.position;
        let distance = to.dot(to).sqrt();
        let forward = to.normalised();
        let right = forward.cross(eye.up).normalised();
        (distance > 0.0 && right.dot(right) > 0.0).then(|| Self {
            position: eye.position,
            right,
            up: right.cross(forward),
            forward,
            near: distance * NEAR_SHARE,
        })
    }

    /// Right, up and depth.
    fn see(&self, p: Vec3) -> Vec3 {
        let d = p - self.position;
        Vec3::new(d.dot(self.right), d.dot(self.up), d.dot(self.forward))
    }
}

/// A vertex in the eye's axes with what shading needs of it.
#[derive(Debug, Clone, Copy)]
struct Vertex {
    seen: Vec3,
    world: Vec3,
    normal: Vec3,
    uv: [[f64; 2]; 2],
    colour: [f64; 4],
}

impl Vertex {
    fn between(a: &Self, b: &Self, t: f64) -> Self {
        let mix = |x: f64, y: f64| x + (y - x) * t;
        let v = |x: Vec3, y: Vec3| x + (y - x) * t;
        Self {
            seen: v(a.seen, b.seen),
            world: v(a.world, b.world),
            normal: v(a.normal, b.normal),
            uv: std::array::from_fn(|s| std::array::from_fn(|i| mix(a.uv[s][i], b.uv[s][i]))),
            colour: std::array::from_fn(|i| mix(a.colour[i], b.colour[i])),
        }
    }
}

/// The part of a triangle in front of the near plane.
fn clip(triangle: [Vertex; 3], near: f64) -> Vec<Vertex> {
    let mut out = Vec::with_capacity(4);
    for i in 0..3 {
        let (a, b) = (&triangle[i], &triangle[(i + 1) % 3]);
        let (ahead_a, ahead_b) = (a.seen.z >= near, b.seen.z >= near);
        if ahead_a {
            out.push(*a);
        }
        if ahead_a != ahead_b {
            out.push(Vertex::between(
                a,
                b,
                (near - a.seen.z) / (b.seen.z - a.seen.z),
            ));
        }
    }
    out
}

/// A point on the canvas.
#[derive(Debug, Clone, Copy)]
struct Spot {
    x: f64,
    y: f64,
    /// Larger is nearer; linear across a flat face.
    nearness: f64,
    /// What makes attributes interpolate correctly.
    weight: f64,
}

struct Screen<'a> {
    view: &'a ModelView,
    basis: Basis,
}

impl Screen<'_> {
    /// Canvas pixels from the centre for a point in the eye's axes, before
    /// the sign of y is turned.
    fn offset(&self, seen: Vec3) -> (f64, f64, f64, f64) {
        match self.view.eye.lens {
            Lens::Perspective { fov } => {
                let focal = self.view.viewport / 2.0 / (fov / 2.0).tan();
                let w = seen.z.recip();
                (focal * seen.x * w, focal * seen.y * w, w, w)
            }
            Lens::Orthographic { unit } => {
                let scale = self.view.viewport * unit;
                (scale * seen.x, scale * seen.y, -seen.z, 1.0)
            }
        }
    }

    fn project(&self, v: &Vertex) -> Spot {
        let (x, y, nearness, weight) = self.offset(v.seen);
        Spot {
            x: self.view.centre[0] + x,
            y: self.view.centre[1] - y,
            nearness,
            weight,
        }
    }
}

/// The farthest the posed model reaches from the viewport's centre, across and
/// down, as shares of the viewport's side. `None` where nothing is in front of
/// the eye.
pub fn reach(posed: &Posed, view: &ModelView) -> Option<[f64; 2]> {
    let screen = Screen {
        basis: Basis::new(&view.eye)?,
        view,
    };
    let mut reach: Option<[f64; 2]> = None;
    for p in posed.primitives.iter().flat_map(|p| &p.positions) {
        let seen = screen.basis.see(view.place.point(*p));
        if seen.z < screen.basis.near {
            continue;
        }
        let (x, y, ..) = screen.offset(seen);
        let [across, down] = reach.unwrap_or_default();
        reach = Some([
            across.max(x.abs() / view.viewport),
            down.max(y.abs() / view.viewport),
        ]);
    }
    reach
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    nearness: f64,
    /// Premultiplied RGBA.
    colour: [u8; 4],
}

const EMPTY: Sample = Sample {
    nearness: f64::NEG_INFINITY,
    colour: [0; 4],
};

/// The textures of a material, ready to be read.
struct Skinning<'a> {
    material: &'a PbrMaterial,
    base: Option<(&'a Mipmapped, usize)>,
    metal_rough: Option<(&'a Mipmapped, usize)>,
    normal: Option<(&'a Mipmapped, usize)>,
    occlusion: Option<(&'a Mipmapped, usize)>,
    emissive: Option<(&'a Mipmapped, usize)>,
}

/// One triangle's shared values.
struct Face<'a> {
    corners: [Vertex; 3],
    spots: [Spot; 3],
    skin: &'a Skinning<'a>,
    /// The mip level of each texture set, from how large the triangle is.
    detail: [f64; 2],
    /// Its far side is the one seen.
    back: bool,
    /// The directions in which the normal map's x and y grow.
    tangent: Option<(Vec3, Vec3)>,
}

fn tone(x: f64) -> f64 {
    1.0 - (-x.max(0.0)).exp()
}

fn to_srgb(x: f64) -> f64 {
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// Which way the x and y of a normal map run over a triangle. The green of a
/// glTF normal map points against the texture's v.
fn tangent(corners: &[Vertex; 3], set: usize) -> Option<(Vec3, Vec3)> {
    let [a, b, c] = corners;
    let (e1, e2) = (b.world - a.world, c.world - a.world);
    let du = [b.uv[set][0] - a.uv[set][0], c.uv[set][0] - a.uv[set][0]];
    let dv = [b.uv[set][1] - a.uv[set][1], c.uv[set][1] - a.uv[set][1]];
    let det = du[0] * dv[1] - du[1] * dv[0];
    if det == 0.0 {
        return None;
    }
    let u = (e1 * dv[1] - e2 * dv[0]) * det.recip();
    let v = (e2 * du[0] - e1 * du[1]) * det.recip();
    Some((u.normalised(), v.normalised() * -1.0))
}

impl Lighting {
    /// What a surface at `at`, facing `normal` and seen from `towards_eye`,
    /// sends to the eye, before the tone curve.
    fn shade(&self, surface: &Surface, at: Vec3, normal: Vec3, towards_eye: Vec3) -> [f64; 3] {
        let Surface {
            base,
            metal,
            roughness,
            occlusion,
            emissive,
        } = *surface;
        let mut out: [f64; 3] = std::array::from_fn(|i| {
            base[i] * self.ambient[i] * AMBIENT_GAIN * occlusion + emissive[i] * LIGHT_GAIN
        });
        let alpha = roughness.max(LEAST_ROUGHNESS).powi(2);
        let seen = normal.dot(towards_eye).max(1e-4);
        for light in &self.lights {
            let (towards, colour, strength) = match *light {
                ModelLight::Point {
                    position,
                    colour,
                    intensity,
                } => {
                    let d = position - at;
                    (d.normalised(), colour, intensity / d.dot(d))
                }
                ModelLight::Spot {
                    position,
                    look_at,
                    angle,
                    colour,
                    intensity,
                } => {
                    let d = position - at;
                    let towards = d.normalised();
                    let inside =
                        towards.dot((position - look_at).normalised()) >= (angle / 2.0).cos();
                    (
                        towards,
                        colour,
                        if inside { intensity / d.dot(d) } else { 0.0 },
                    )
                }
                ModelLight::Directional {
                    towards,
                    colour,
                    illuminance,
                } => (towards.normalised(), colour, illuminance),
            };
            let facing = normal.dot(towards);
            if facing <= 0.0 || !strength.is_finite() || strength <= 0.0 {
                continue;
            }
            let half = (towards + towards_eye).normalised();
            let along = normal.dot(half).max(0.0);
            // The GGX distribution and Smith's joint visibility (appendix B).
            let spread = along * along * (alpha * alpha - 1.0) + 1.0;
            let distribution = alpha * alpha / (PI * spread * spread);
            let shadowed = |cos: f64| (cos * cos * (1.0 - alpha * alpha) + alpha * alpha).sqrt();
            let visibility = 0.5 / (facing * shadowed(seen) + seen * shadowed(facing));
            let grazing = (1.0 - towards_eye.dot(half).max(0.0)).powi(5);
            for (i, total) in out.iter_mut().enumerate() {
                let head_on = DIELECTRIC + (base[i] - DIELECTRIC) * metal;
                let fresnel = head_on + (1.0 - head_on) * grazing;
                let diffuse = (1.0 - fresnel) * base[i] * (1.0 - metal) / PI;
                *total += (diffuse + fresnel * distribution * visibility)
                    * colour[i]
                    * strength
                    * facing
                    * LIGHT_GAIN;
            }
        }
        out
    }
}

/// What a material is at one point.
struct Surface {
    base: [f64; 3],
    metal: f64,
    roughness: f64,
    occlusion: f64,
    emissive: [f64; 3],
}

impl Face<'_> {
    /// The premultiplied colour where the corners have `shares`; `None` where
    /// the material cuts it away.
    fn colour(&self, shares: [f64; 3], view: &ModelView, basis: &Basis) -> Option<[u8; 4]> {
        let weighted: [f64; 3] = std::array::from_fn(|i| shares[i] * self.spots[i].weight);
        let total: f64 = weighted.iter().sum();
        let w = weighted.map(|v| v / total);
        let [a, b, c] = &self.corners;
        let mix = |x: f64, y: f64, z: f64| x * w[0] + y * w[1] + z * w[2];
        let mix3 = |x: Vec3, y: Vec3, z: Vec3| x * w[0] + y * w[1] + z * w[2];
        let at = mix3(a.world, b.world, c.world);
        let uv = |set: usize| {
            [
                mix(a.uv[set][0], b.uv[set][0], c.uv[set][0]),
                mix(a.uv[set][1], b.uv[set][1], c.uv[set][1]),
            ]
        };
        let read = |texture: Option<(&Mipmapped, usize)>| {
            texture.map(|(t, set)| t.read(uv(set), self.detail[set]))
        };
        let material = self.skin.material;
        let texel = read(self.skin.base).unwrap_or([1.0; 4]);
        let vertex: [f64; 4] = std::array::from_fn(|i| mix(a.colour[i], b.colour[i], c.colour[i]));
        let alpha = (material.base[3] * texel[3] * vertex[3]).clamp(0.0, 1.0);
        let alpha = match material.alpha_mode {
            AlphaMode::Opaque => 1.0,
            AlphaMode::Mask if alpha < material.alpha_cutoff => return None,
            AlphaMode::Mask => 1.0,
            AlphaMode::Blend => alpha,
        };
        // Colour textures are sRGB; the others are plain numbers.
        let base: [f64; 3] =
            std::array::from_fn(|i| material.base[i] * to_linear(texel[i]) * vertex[i]);
        let rough_metal = read(self.skin.metal_rough).unwrap_or([1.0; 4]);
        let occlusion = read(self.skin.occlusion)
            .map_or(1.0, |t| 1.0 + material.occlusion_strength * (t[0] - 1.0));
        let glow = read(self.skin.emissive).unwrap_or([1.0; 4]);
        let surface = Surface {
            base,
            metal: (material.metallic * rough_metal[2]).clamp(0.0, 1.0),
            roughness: (material.roughness * rough_metal[1]).clamp(0.0, 1.0),
            occlusion,
            emissive: std::array::from_fn(|i| {
                let lit = if self.skin.emissive.is_some() {
                    to_linear(glow[i])
                } else {
                    1.0
                };
                material.emissive[i] * lit
            }),
        };
        let mut normal = mix3(a.normal, b.normal, c.normal).normalised();
        if let (Some((u, v)), Some(t)) = (self.tangent, read(self.skin.normal)) {
            let x = (t[0] * 2.0 - 1.0) * material.normal_scale;
            let y = (t[1] * 2.0 - 1.0) * material.normal_scale;
            let z = t[2] * 2.0 - 1.0;
            // Made square to the surface's own normal.
            let u = (u - normal * normal.dot(u)).normalised();
            let v = (v - normal * normal.dot(v)).normalised();
            normal = (u * x + v * y + normal * z).normalised();
        }
        if self.back {
            normal = normal * -1.0;
        }
        let towards_eye = match view.eye.lens {
            Lens::Perspective { .. } => (basis.position - at).normalised(),
            Lens::Orthographic { .. } => basis.forward * -1.0,
        };
        let light = view.lighting.shade(&surface, at, normal, towards_eye);
        let byte = |v: f64| (v.clamp(0.0, 1.0) * f64::from(u8::MAX)).round() as u8;
        let [r, g, b] = light.map(|v| byte(to_srgb(tone(v)) * alpha));
        Some([r, g, b, byte(alpha)])
    }
}

struct Raster {
    width: u32,
    height: u32,
    samples: Vec<[Sample; 4]>,
}

impl Raster {
    /// `blend` lays the face over what is there and leaves the depth alone.
    fn face(&mut self, face: &Face, view: &ModelView, basis: &Basis, blend: bool) {
        let [p, q, r] = face.spots;
        let area = edge_of((p.x, p.y), (q.x, q.y), (r.x, r.y));
        if area == 0.0 || !area.is_finite() {
            return;
        }
        let columns = span([p.x, q.x, r.x], self.width);
        for y in span([p.y, q.y, r.y], self.height) {
            for x in columns.clone() {
                let at = y as usize * self.width as usize + x as usize;
                let Some(pixel) = self.samples.get_mut(at) else {
                    continue;
                };
                let mut covered = [None; 4];
                let mut middle = [0.0; 3];
                let mut hits = 0.0;
                for ((slot, sample), offset) in covered.iter_mut().zip(pixel.iter()).zip(SAMPLES) {
                    let s = (f64::from(x) + offset[0], f64::from(y) + offset[1]);
                    let shares = [
                        edge_of((q.x, q.y), (r.x, r.y), s) / area,
                        edge_of((r.x, r.y), (p.x, p.y), s) / area,
                        edge_of((p.x, p.y), (q.x, q.y), s) / area,
                    ];
                    if shares.iter().any(|&v| v < 0.0) {
                        continue;
                    }
                    let nearness =
                        shares[0] * p.nearness + shares[1] * q.nearness + shares[2] * r.nearness;
                    if nearness <= sample.nearness {
                        continue;
                    }
                    *slot = Some(nearness);
                    for (m, v) in middle.iter_mut().zip(shares) {
                        *m += v;
                    }
                    hits += 1.0;
                }
                if hits == 0.0 {
                    continue;
                }
                // Shaded once, at the middle of the samples it covers.
                let Some(colour) = face.colour(middle.map(|m| m / hits), view, basis) else {
                    continue;
                };
                for (sample, nearness) in pixel.iter_mut().zip(covered) {
                    let Some(nearness) = nearness else {
                        continue;
                    };
                    if blend {
                        let keep = u16::from(u8::MAX - colour[3]);
                        sample.colour = std::array::from_fn(|i| {
                            let under = u16::from(sample.colour[i]) * keep / u16::from(u8::MAX);
                            colour[i].saturating_add(under as u8)
                        });
                    } else {
                        *sample = Sample { nearness, colour };
                    }
                }
            }
        }
    }

    fn resolve(&self) -> Vec<u8> {
        self.samples
            .iter()
            .flat_map(|pixel| {
                std::array::from_fn::<u8, 4, _>(|i| {
                    let sum: u16 = pixel.iter().map(|s| u16::from(s.colour[i])).sum();
                    ((sum + 2) / 4) as u8
                })
            })
            .collect()
    }
}

/// A triangle waiting to be laid over the opaque ones.
struct SeeThrough<'a> {
    face: Face<'a>,
    depth: f64,
}

fn vertex(
    primitive: &Primitive,
    posed: &PosedPrimitive,
    index: usize,
    screen: &Screen,
    normals: &Affine,
) -> Option<Vertex> {
    let world = screen.view.place.point(*posed.positions.get(index)?);
    Some(Vertex {
        seen: screen.basis.see(world),
        world,
        normal: normals
            .direction(posed.normals.get(index).copied().unwrap_or_default())
            .normalised(),
        uv: std::array::from_fn(|set| primitive.uvs[set].get(index).copied().unwrap_or_default()),
        colour: primitive.colours.get(index).copied().unwrap_or([1.0; 4]),
    })
}

/// The posed model as `view` shows it, as premultiplied RGBA of `width` by
/// `height` pixels, row by row from the top.
pub fn render(
    model: &Model,
    posed: &Posed,
    view: &ModelView,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, Error> {
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(Error::CanvasTooLarge { width, height });
    }
    let mut raster = Raster {
        width,
        height,
        samples: vec![[EMPTY; 4]; width as usize * height as usize],
    };
    let Some(basis) = Basis::new(&view.eye) else {
        return Ok(raster.resolve());
    };
    let screen = Screen { view, basis };
    // Many textures may show one picture, whose levels are made once.
    let mut made = std::collections::HashMap::new();
    let mut textures: Vec<Mipmapped> = Vec::with_capacity(model.textures.len());
    for texture in &model.textures {
        let first = *made
            .entry(std::sync::Arc::as_ptr(&texture.image))
            .or_insert(textures.len());
        let next = match textures.get(first) {
            Some(like) => Mipmapped::like(texture.clone(), like),
            None => Mipmapped::new(texture.clone()),
        };
        textures.push(next);
    }
    let standard = PbrMaterial::default();
    let skins: Vec<Skinning> = model
        .materials
        .iter()
        .chain([&standard])
        .map(|material| {
            let find =
                |r: Option<TextureRef>| r.and_then(|r| Some((textures.get(r.texture)?, r.set)));
            Skinning {
                material,
                base: find(material.base_texture),
                metal_rough: find(material.metal_rough_texture),
                normal: find(material.normal_texture),
                occlusion: find(material.occlusion_texture),
                emissive: find(material.emissive_texture),
            }
        })
        .collect();
    let normals = view.place.normals();
    let mirrored_place = view.place.mirrors();
    let mut see_through: Vec<SeeThrough> = Vec::new();
    for placed in &posed.primitives {
        let Some(primitive) = model
            .meshes
            .get(placed.mesh)
            .and_then(|m| m.get(placed.primitive))
        else {
            continue;
        };
        let number = primitive.material.unwrap_or(model.materials.len());
        let Some(skin) = skins.get(number) else {
            continue;
        };
        for triangle in &primitive.triangles {
            let corner =
                |i: usize| vertex(primitive, placed, triangle[i] as usize, &screen, &normals);
            let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
                continue;
            };
            let whole = [a, b, c];
            let cut = clip(whole, screen.basis.near);
            for i in 1..cut.len().saturating_sub(1) {
                let corners = [cut[0], cut[i], cut[i + 1]];
                let spots = corners.map(|v| screen.project(&v));
                let [p, q, r] = spots;
                let area = edge_of((p.x, p.y), (q.x, q.y), (r.x, r.y));
                // A front face runs anticlockwise on screen (3.7.2.1).
                let back = (area > 0.0) != (placed.mirrored != mirrored_place);
                if back && !skin.material.double_sided {
                    continue;
                }
                let detail = std::array::from_fn(|set| {
                    let [a, b, c] = corners.map(|v| (v.uv[set][0], v.uv[set][1]));
                    let texels = edge_of(a, b, c).abs();
                    if texels > 0.0 && area.abs() > 0.0 {
                        // Half the logarithm of the ratio of the areas.
                        0.5 * (texels / area.abs()).log2()
                    } else {
                        0.0
                    }
                });
                let face = Face {
                    tangent: skin.normal.and_then(|(_, set)| tangent(&whole, set)),
                    corners,
                    spots,
                    skin,
                    detail,
                    back,
                };
                if skin.material.alpha_mode == AlphaMode::Blend {
                    let depth = corners.iter().map(|v| v.seen.z).sum::<f64>() / 3.0;
                    see_through.push(SeeThrough { face, depth });
                } else {
                    raster.face(&face, view, &screen.basis, false);
                }
            }
        }
    }
    // The farthest first.
    see_through.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    for waiting in &see_through {
        raster.face(&waiting.face, view, &screen.basis, true);
    }
    Ok(raster.resolve())
}
