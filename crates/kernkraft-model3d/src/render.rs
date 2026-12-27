// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A depth-buffered rasteriser with four samples a pixel.
//!
//! Colour is worked out as PowerPoint's export shows it: the lights stand fixed
//! to the model while the camera moves round it, so only the shine changes with
//! the view. On the sRGB values themselves: the material's ambient under the rig's, its diffuse under each
//! light by the angle to the surface, and its specular by Phong's reflection
//! (Blinn's half angle where the material says so) to the material's power.
//! The two Fresnel values, `metal` and translucency are not applied.

use crate::{Camera, Error, Material, Mesh, Projected, Rig, Surface, Vec3};

/// The largest canvas, 4096 by 2160: at 16 bytes a sample and four samples a
/// pixel it holds about 570 MB, which bounds memory and covers a 4K slide.
pub const MAX_PIXELS: u64 = 4096 * 2160;

/// The standard four sample positions within a pixel (Vulkan specification,
/// 'Standard Sample Locations').
pub(crate) const SAMPLES: [[f64; 2]; 4] = [
    [0.375, 0.125],
    [0.875, 0.375],
    [0.125, 0.625],
    [0.625, 0.875],
];

#[derive(Debug, Clone, Copy)]
struct Sample {
    nearness: f64,
    colour: Option<[u8; 3]>,
}

const EMPTY: Sample = Sample {
    nearness: f64::NEG_INFINITY,
    colour: None,
};

#[derive(Debug, Clone)]
pub struct Canvas {
    width: u32,
    height: u32,
    samples: Vec<[Sample; 4]>,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Result<Self, Error> {
        let pixels = u64::from(width) * u64::from(height);
        if pixels > MAX_PIXELS {
            return Err(Error::CanvasTooLarge { width, height });
        }
        Ok(Self {
            width,
            height,
            samples: vec![[EMPTY; 4]; pixels as usize],
        })
    }

    /// Draws an opaque mesh. What is nearer covers what is farther, whatever
    /// the order of the calls. A triangle that reaches the eye is left out.
    pub fn draw(
        &mut self,
        mesh: &Mesh,
        camera: &Camera,
        colour: [u8; 3],
        material: Material,
        rig: &Rig,
    ) {
        let points: Vec<Option<Projected>> = mesh
            .positions()
            .iter()
            .map(|&p| camera.project(p))
            .collect();
        let view = camera.towards_eye();
        let [r, g, b] = colour.map(|c| f64::from(c) / f64::from(u8::MAX));
        let surface = material.surface([r, g, b, 1.0]);
        for triangle in mesh.triangles() {
            let corner = |i: usize| {
                let index = triangle[i] as usize;
                Some(((*points.get(index)?)?, *mesh.normals().get(index)?))
            };
            let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
                continue;
            };
            self.triangle([a, b, c], &surface, rig, view);
        }
    }

    fn triangle(
        &mut self,
        corners: [(Projected, Vec3); 3],
        surface: &Surface,
        rig: &Rig,
        view: Vec3,
    ) {
        let [p, q, r] = corners.map(|(point, _)| point);
        // Twice the signed area: positive when the outward side is seen.
        let area = edge(&p, &q, r.x, r.y);
        if area == 0.0 || !area.is_finite() {
            return;
        }
        let side = area.signum();
        let columns = span([p.x, q.x, r.x], self.width);
        for y in span([p.y, q.y, r.y], self.height) {
            for x in columns.clone() {
                let at = y as usize * self.width as usize + x as usize;
                let Some(pixel) = self.samples.get_mut(at) else {
                    continue;
                };
                for (sample, offset) in pixel.iter_mut().zip(SAMPLES) {
                    let (sx, sy) = (f64::from(x) + offset[0], f64::from(y) + offset[1]);
                    let share = [
                        edge(&q, &r, sx, sy) / area,
                        edge(&r, &p, sx, sy) / area,
                        edge(&p, &q, sx, sy) / area,
                    ];
                    if share.iter().any(|&s| s < 0.0) {
                        continue;
                    }
                    let nearness =
                        share[0] * p.nearness + share[1] * q.nearness + share[2] * r.nearness;
                    if nearness <= sample.nearness {
                        continue;
                    }
                    let normal = corners
                        .iter()
                        .zip(share)
                        .fold(Vec3::default(), |sum, (&(point, normal), s)| {
                            sum + normal * (s * point.weight)
                        })
                        .normalised();
                    // Seen from behind, the face's other side is the lit one.
                    let lit = shade(surface, rig, normal * side, view);
                    *sample = Sample {
                        nearness,
                        colour: Some(lit),
                    };
                }
            }
        }
    }

    /// The picture as premultiplied RGBA, row by row from the top.
    pub fn resolve(&self) -> Vec<u8> {
        let count = SAMPLES.len() as f64;
        self.samples
            .iter()
            .flat_map(|pixel| {
                let mut sum = [0.0_f64; 4];
                for colour in pixel.iter().filter_map(|s| s.colour) {
                    for (total, channel) in sum.iter_mut().zip(colour) {
                        *total += f64::from(channel);
                    }
                    sum[3] += f64::from(u8::MAX);
                }
                sum.map(|total| (total / count).round() as u8)
            })
            .collect()
    }
}

fn edge(from: &Projected, to: &Projected, x: f64, y: f64) -> f64 {
    edge_of((from.x, from.y), (to.x, to.y), (x, y))
}

/// Twice the signed area of the triangle `from`, `to`, `at`.
pub(crate) fn edge_of(from: (f64, f64), to: (f64, f64), at: (f64, f64)) -> f64 {
    (to.0 - from.0) * (at.1 - from.1) - (to.1 - from.1) * (at.0 - from.0)
}

/// `colour` in `material` under `rig`, on a surface facing `normal` while the
/// camera looks from `view`, both in model space: for a face drawn as a shape
/// rather than as a mesh.
pub fn lit(colour: [u8; 3], material: Material, rig: &Rig, normal: Vec3, view: Vec3) -> [u8; 3] {
    let [r, g, b] = colour.map(|c| f64::from(c) / f64::from(u8::MAX));
    shade(
        &material.surface([r, g, b, 1.0]),
        rig,
        normal.normalised(),
        view.normalised(),
    )
}

/// The colour of a surface facing `normal`, seen from `view`.
fn shade(surface: &Surface, rig: &Rig, normal: Vec3, view: Vec3) -> [u8; 3] {
    let mut sum: [f64; 3] =
        std::array::from_fn(|i| surface.emissive[i] + surface.ambient[i] * rig.ambient[i]);
    for light in rig.lights {
        let towards = light.towards();
        let facing = normal.dot(towards);
        let diffuse = if light.diffuse {
            (facing * light.scale + light.offset).max(0.0)
        } else {
            0.0
        };
        let shine = if light.specular && facing > 0.0 {
            let along = if surface.blinn_highlight {
                normal.dot((towards + view).normalised())
            } else {
                (normal * (2.0 * facing) - towards).dot(view)
            };
            along.max(0.0).powf(surface.specular_power)
        } else {
            0.0
        };
        for (i, total) in sum.iter_mut().enumerate() {
            *total +=
                light.colour[i] * (surface.diffuse[i] * diffuse + surface.specular[i] * shine);
        }
    }
    sum.map(|v| (v.clamp(0.0, 1.0) * f64::from(u8::MAX)).round() as u8)
}

/// The pixels a triangle's extent touches, kept inside the canvas.
pub(crate) fn span(values: [f64; 3], limit: u32) -> std::ops::Range<u32> {
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let clamp = |v: f64| v.clamp(0.0, f64::from(limit)) as u32;
    clamp(low.floor())..clamp(high.ceil())
}
