// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! An extruded outline with a bevel on its front face.

use crate::extrude::{bridge, number, triangulate, Ring};
use crate::{bevel_width, extrude, offset, Bevel, Error, Mesh, OutlinePoint, Vec3};

/// `a:bevelT`: a profile run round the front face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopBevel {
    pub profile: Bevel,
    /// How far it reaches into the face; no more than half the shape is used.
    pub width: f64,
    /// How far it rises towards the viewer from the top of the extrusion
    /// ([MS-OI29500] 2.1.1269).
    pub height: f64,
    /// Chords to each curve of the profile.
    pub steps: u32,
}

/// As `extrude`, with the front face raised on the bevel: the walls still run
/// from z = 0 to z = `-depth`, and the face left inside the bevel lies above
/// z = 0. Refused when the shape is too narrow somewhere for the bevel's width.
pub fn bevelled(
    outline: &[OutlinePoint],
    holes: &[Vec<OutlinePoint>],
    depth: f64,
    bevel: TopBevel,
) -> Result<Mesh, Error> {
    let width = bevel_width(outline, bevel.width);
    if !bevel.height.is_finite() || bevel.height < 0.0 || !width.is_finite() {
        return Err(Error::BadOutline);
    }
    // The walls and the back face are the plain solid's; its front face, which
    // is what lies wholly at z = 0 facing the viewer, gives way to the bevel.
    let plain = extrude(outline, holes, depth)?;
    let mut positions = plain.positions().to_vec();
    let facing = |t: &[u32; 3]| {
        let [Some(a), Some(b), Some(c)] = t.map(|i| positions.get(i as usize)) else {
            return false;
        };
        a.z == 0.0 && b.z == 0.0 && c.z == 0.0 && (*b - *a).cross(*c - *a).z > 0.0
    };
    let mut triangles: Vec<[u32; 3]> = plain
        .triangles()
        .iter()
        .copied()
        .filter(|t| !facing(t))
        .collect();

    let profile = bevel.profile.profile(bevel.steps);
    // Each step of the profile is a band of its own between two rings.
    let mut below: Option<Vec<Ring>> = None;
    let mut top = Vec::new();
    for &[rise, inset] in &profile {
        let moved = offset(outline, holes, inset * width)?;
        let (_, rings) = number(&moved.outline, &moved.holes)?;
        let z = rise * bevel.height;
        if let Some(lower) = &below {
            let first = u32::try_from(positions.len()).map_err(|_| Error::BadOutline)?;
            let count = u32::try_from(top.len()).map_err(|_| Error::BadOutline)?;
            positions.extend_from_slice(&top);
            positions.extend(rings.iter().flatten().map(|&(_, p)| Vec3::new(p.x, p.y, z)));
            for ring in lower {
                for (&(i, _), &(j, _)) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    let (a, b) = (first + i, first + j);
                    triangles.push([a, b, b + count]);
                    triangles.push([a, b + count, a + count]);
                }
            }
        }
        top = rings
            .iter()
            .flatten()
            .map(|&(_, p)| Vec3::new(p.x, p.y, z))
            .collect();
        below = Some(rings);
    }
    let cap = triangulate(bridge(below.ok_or(Error::BadOutline)?)?)?;
    let first = u32::try_from(positions.len()).map_err(|_| Error::BadOutline)?;
    positions.extend_from_slice(&top);
    triangles.extend(cap.into_iter().map(|t| t.map(|i| first + i)));
    Mesh::new(positions, triangles)
}
