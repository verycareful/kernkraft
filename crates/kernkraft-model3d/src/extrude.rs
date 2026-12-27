// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A flat outline given depth: front face, back face and the walls between.

use crate::{Error, Mesh, Vec3};

/// A point of a closed outline, in the z = 0 plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutlinePoint {
    pub x: f64,
    pub y: f64,
    /// The outline curves through this point, so the walls on both sides share
    /// its normal. Otherwise it is a sharp corner.
    pub smooth: bool,
}

/// The solid from z = 0 back to z = `-depth`. The outline may run either way
/// round and may be concave, but must not cross itself; holes are not taken. A
/// `depth` of zero gives the front face alone.
pub fn extrude(outline: &[OutlinePoint], depth: f64) -> Result<Mesh, Error> {
    let count = u32::try_from(outline.len()).map_err(|_| Error::BadOutline)?;
    let finite = outline.iter().all(|p| p.x.is_finite() && p.y.is_finite());
    if count < 3 || !finite || !depth.is_finite() || depth < 0.0 {
        return Err(Error::BadOutline);
    }
    let mut points = outline.to_vec();
    // Clockwise on the canvas from here on, which faces the viewer.
    if twice_area(&points) < 0.0 {
        points.reverse();
    }
    let face = triangulate(&points)?;

    let at = |p: &OutlinePoint, z: f64| Vec3::new(p.x, p.y, z);
    let mut positions: Vec<Vec3> = points.iter().map(|p| at(p, 0.0)).collect();
    let mut triangles = face.clone();
    if depth > 0.0 {
        positions.extend(points.iter().map(|p| at(p, -depth)));
        triangles.extend(
            face.iter()
                .map(|&[a, b, c]| [a + count, c + count, b + count]),
        );

        // The front and back wall vertex of each smooth point, once made.
        let mut shared: Vec<Option<[u32; 2]>> = vec![None; points.len()];
        let mut wall = |i: usize, p: &OutlinePoint| {
            if let Some(Some(pair)) = shared.get(i) {
                return Ok(*pair);
            }
            let first = u32::try_from(positions.len()).map_err(|_| Error::BadOutline)?;
            positions.extend([at(p, 0.0), at(p, -depth)]);
            let pair = [first, first + 1];
            if p.smooth {
                if let Some(slot) = shared.get_mut(i) {
                    *slot = Some(pair);
                }
            }
            Ok(pair)
        };
        let edges = points.iter().enumerate();
        let next = points.iter().enumerate().cycle().skip(1);
        for ((i, p), (j, q)) in edges.zip(next) {
            let [front_p, back_p] = wall(i, p)?;
            let [front_q, back_q] = wall(j, q)?;
            triangles.push([front_p, back_p, back_q]);
            triangles.push([front_p, back_q, front_q]);
        }
    }
    Mesh::new(positions, triangles)
}

/// Twice the signed area, positive for an outline clockwise on the canvas.
fn twice_area(points: &[OutlinePoint]) -> f64 {
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(p, q)| p.x * q.y - q.x * p.y)
        .sum()
}

fn turn(a: &OutlinePoint, b: &OutlinePoint, c: &OutlinePoint) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// Ear clipping: cuts off one corner triangle that holds no other point, until
/// three points are left.
fn triangulate(points: &[OutlinePoint]) -> Result<Vec<[u32; 3]>, Error> {
    let mut left: Vec<(u32, OutlinePoint)> = (0..).zip(points.iter().copied()).collect();
    let mut triangles = Vec::new();
    while left.len() >= 3 {
        let n = left.len();
        let ear = (0..n).find_map(|i| {
            let (ia, a) = *left.get((i + n - 1) % n)?;
            let (ib, b) = *left.get(i)?;
            let (ic, c) = *left.get((i + 1) % n)?;
            let bend = turn(&a, &b, &c);
            if bend == 0.0 {
                // Three points in a line: the middle one adds no area.
                return Some((i, None));
            }
            let blocked = left.iter().any(|(_, p)| {
                let is_corner = [a, b, c].iter().any(|k| k.x == p.x && k.y == p.y);
                !is_corner
                    && turn(&a, &b, p) >= 0.0
                    && turn(&b, &c, p) >= 0.0
                    && turn(&c, &a, p) >= 0.0
            });
            (bend > 0.0 && !blocked).then_some((i, Some([ia, ib, ic])))
        });
        let (i, triangle) = ear.ok_or(Error::BadOutline)?;
        triangles.extend(triangle);
        left.remove(i);
    }
    if triangles.is_empty() {
        return Err(Error::BadOutline);
    }
    Ok(triangles)
}
