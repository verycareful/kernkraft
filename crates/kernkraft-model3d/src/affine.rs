// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Affine transforms in three dimensions, and the quaternions of glTF.

use crate::Vec3;

/// A linear map and a translation, as the three rows of a 3 by 4 matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine(pub [[f64; 4]; 3]);

impl Default for Affine {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine {
    pub const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    pub fn translation(by: Vec3) -> Self {
        Self([
            [1.0, 0.0, 0.0, by.x],
            [0.0, 1.0, 0.0, by.y],
            [0.0, 0.0, 1.0, by.z],
        ])
    }

    pub fn scaling(by: Vec3) -> Self {
        Self([
            [by.x, 0.0, 0.0, 0.0],
            [0.0, by.y, 0.0, 0.0],
            [0.0, 0.0, by.z, 0.0],
        ])
    }

    /// The turn of a unit quaternion (x, y, z, w), as the glTF 2.0
    /// specification (3.5, Transformations) writes its matrix.
    pub fn rotation(q: [f64; 4]) -> Self {
        let [x, y, z, w] = q;
        Self([
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - z * w),
                2.0 * (x * z + y * w),
                0.0,
            ],
            [
                2.0 * (x * y + z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - x * w),
                0.0,
            ],
            [
                2.0 * (x * z - y * w),
                2.0 * (y * z + x * w),
                1.0 - 2.0 * (x * x + y * y),
                0.0,
            ],
        ])
    }

    /// `self` applied after `first`.
    pub fn after(&self, first: &Self) -> Self {
        let a = &self.0;
        let b = &first.0;
        Self(std::array::from_fn(|r| {
            std::array::from_fn(|c| {
                let linear: f64 = (0..3).map(|k| a[r][k] * b[k][c]).sum();
                if c == 3 {
                    linear + a[r][3]
                } else {
                    linear
                }
            })
        }))
    }

    pub fn point(&self, p: Vec3) -> Vec3 {
        let row = |r: &[f64; 4]| r[0] * p.x + r[1] * p.y + r[2] * p.z + r[3];
        let [a, b, c] = &self.0;
        Vec3::new(row(a), row(b), row(c))
    }

    /// A direction: the linear part alone.
    pub fn direction(&self, v: Vec3) -> Vec3 {
        let row = |r: &[f64; 4]| r[0] * v.x + r[1] * v.y + r[2] * v.z;
        let [a, b, c] = &self.0;
        Vec3::new(row(a), row(b), row(c))
    }

    /// The map that carries surface normals, up to their length: the linear
    /// part's inverse transposed. It is the cofactors, turned round where the
    /// determinant is negative, so it also serves a flattening transform.
    pub fn normals(&self) -> Self {
        let [a, b, c] = self.0.map(|r| Vec3::new(r[0], r[1], r[2]));
        let sign = if self.mirrors() { -1.0 } else { 1.0 };
        let rows = [b.cross(c), c.cross(a), a.cross(b)];
        Self(rows.map(|v| [v.x * sign, v.y * sign, v.z * sign, 0.0]))
    }

    /// Whether the map turns a right hand into a left one.
    pub fn mirrors(&self) -> bool {
        let [a, b, c] = self.0.map(|r| Vec3::new(r[0], r[1], r[2]));
        a.dot(b.cross(c)) < 0.0
    }
}
