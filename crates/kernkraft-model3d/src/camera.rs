// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! From model space to the canvas.

use crate::{Rotation, Vec3};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Projection {
    /// Orthographic: depth does not change size.
    #[default]
    Parallel,
    /// Parallel rays at a slant: depth does not change size, and each unit
    /// behind the z = 0 plane shifts a point by `shift` on the canvas.
    Oblique { shift: [f64; 2] },
    /// Seen from `eye_distance` in front of the z = 0 plane, which keeps its
    /// size.
    Perspective { eye_distance: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Turns the model about its origin.
    pub rotation: Rotation,
    pub projection: Projection,
    /// Canvas pixels per model unit.
    pub zoom: f64,
    /// Where the model's origin lands on the canvas, in pixels.
    pub centre: [f64; 2],
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            rotation: Rotation::IDENTITY,
            projection: Projection::Parallel,
            zoom: 1.0,
            centre: [0.0, 0.0],
        }
    }
}

/// A point on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projected {
    pub x: f64,
    pub y: f64,
    /// Larger is nearer. It varies linearly across a projected flat face, so
    /// it can be interpolated in canvas space.
    pub nearness: f64,
    /// The weight that makes attributes interpolate correctly in perspective;
    /// one in a parallel projection.
    pub weight: f64,
}

impl Camera {
    /// From the model towards the eye, in model space.
    pub fn towards_eye(&self) -> Vec3 {
        let straight = match self.projection {
            Projection::Oblique { shift } => Vec3::new(shift[0], shift[1], 1.0),
            _ => Vec3::new(0.0, 0.0, 1.0),
        };
        self.rotation.inverse().apply(straight).normalised()
    }

    /// `None` for a point level with the eye or behind it.
    pub fn project(&self, point: Vec3) -> Option<Projected> {
        let turned = self.rotation.apply(point);
        let mut shifted = [turned.x, turned.y];
        let (scale, nearness, weight) = match self.projection {
            Projection::Parallel => (1.0, turned.z, 1.0),
            Projection::Oblique { shift } => {
                shifted = [
                    turned.x - shift[0] * turned.z,
                    turned.y - shift[1] * turned.z,
                ];
                (1.0, turned.z, 1.0)
            }
            Projection::Perspective { eye_distance } => {
                let away = eye_distance - turned.z;
                if away <= 0.0 || !away.is_finite() {
                    return None;
                }
                (eye_distance / away, away.recip(), away.recip())
            }
        };
        Some(Projected {
            x: self.centre[0] + self.zoom * scale * shifted[0],
            y: self.centre[1] + self.zoom * scale * shifted[1],
            nearness,
            weight,
        })
    }
}
