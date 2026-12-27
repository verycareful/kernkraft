// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Triangle meshes.

use crate::{Error, Vec3};

/// Triangles with a normal at each vertex. A triangle's outward side is the one
/// from which its corners run the way (0, 0), (1, 0), (1, 1) do on the canvas.
/// Faces that should meet at a sharp edge use their own vertices.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

impl Mesh {
    /// Each vertex's normal is the mean of the faces that share it, weighted by
    /// their areas.
    pub fn new(positions: Vec<Vec3>, triangles: Vec<[u32; 3]>) -> Result<Self, Error> {
        let count = positions.len();
        let mut normals = vec![Vec3::default(); count];
        for triangle in &triangles {
            let mut corners = [Vec3::default(); 3];
            for (corner, &index) in corners.iter_mut().zip(triangle) {
                *corner = *positions
                    .get(index as usize)
                    .ok_or(Error::VertexOutOfRange { index, count })?;
            }
            let [a, b, c] = corners;
            // Twice the face's area long, which is the weighting.
            let face = (b - a).cross(c - a);
            for &index in triangle {
                if let Some(normal) = normals.get_mut(index as usize) {
                    *normal = *normal + face;
                }
            }
        }
        for normal in &mut normals {
            *normal = normal.normalised();
        }
        Ok(Self {
            positions,
            normals,
            triangles,
        })
    }

    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    pub fn normals(&self) -> &[Vec3] {
        &self.normals
    }

    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }
}
