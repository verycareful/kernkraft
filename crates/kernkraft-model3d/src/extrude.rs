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

pub(crate) type Ring = Vec<(u32, OutlinePoint)>;

/// The solid from z = 0 back to z = `-depth`. The outline and its holes may run
/// either way round and may be concave. No edge may cross another, and each
/// hole lies inside the outline and outside the other holes. A `depth` of zero
/// gives the front face alone.
pub fn extrude(
    outline: &[OutlinePoint],
    holes: &[Vec<OutlinePoint>],
    depth: f64,
) -> Result<Mesh, Error> {
    if !depth.is_finite() || depth < 0.0 {
        return Err(Error::BadOutline);
    }
    let (points, rings) = number(outline, holes)?;
    let count = u32::try_from(points.len()).map_err(|_| Error::BadOutline)?;
    check_rings(&rings)?;
    let face = triangulate(bridge(rings.clone())?)?;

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
        let mut wall = |i: u32, p: &OutlinePoint| {
            if let Some(Some(pair)) = shared.get(i as usize) {
                return Ok(*pair);
            }
            let first = u32::try_from(positions.len()).map_err(|_| Error::BadOutline)?;
            positions.extend([at(p, 0.0), at(p, -depth)]);
            let pair = [first, first + 1];
            if p.smooth {
                if let Some(slot) = shared.get_mut(i as usize) {
                    *slot = Some(pair);
                }
            }
            Ok(pair)
        };
        for ring in &rings {
            for ((i, p), (j, q)) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                let [front_p, back_p] = wall(*i, p)?;
                let [front_q, back_q] = wall(*j, q)?;
                triangles.push([front_p, back_p, back_q]);
                triangles.push([front_p, back_q, front_q]);
            }
        }
    }
    Mesh::new(positions, triangles)
}

/// Every ring numbered into one list of points, the outline clockwise on the
/// canvas (which faces the viewer) and the holes the other way.
pub(crate) fn number(
    outline: &[OutlinePoint],
    holes: &[Vec<OutlinePoint>],
) -> Result<(Vec<OutlinePoint>, Vec<Ring>), Error> {
    let mut points: Vec<OutlinePoint> = Vec::new();
    let mut rings: Vec<Ring> = Vec::new();
    for (i, given) in std::iter::once(outline)
        .chain(holes.iter().map(Vec::as_slice))
        .enumerate()
    {
        let finite = given.iter().all(|p| p.x.is_finite() && p.y.is_finite());
        if given.len() < 3 || !finite {
            return Err(Error::BadOutline);
        }
        let mut ring = given.to_vec();
        if (twice_area(&ring) < 0.0) == (i == 0) {
            ring.reverse();
        }
        let first = u32::try_from(points.len()).map_err(|_| Error::BadOutline)?;
        rings.push((first..).zip(ring.iter().copied()).collect());
        points.extend(ring);
    }
    Ok((points, rings))
}

/// Refuses edges that cross and holes that are not where a hole can be.
pub(crate) fn check_rings(rings: &[Ring]) -> Result<(), Error> {
    let edges: Vec<[OutlinePoint; 2]> = rings
        .iter()
        .flat_map(|ring| ring.iter().zip(ring.iter().cycle().skip(1)))
        .map(|(&(_, a), &(_, b))| [a, b])
        .collect();
    let apart = |p: f64, q: f64| (p > 0.0 && q < 0.0) || (p < 0.0 && q > 0.0);
    for (i, [a, b]) in edges.iter().enumerate() {
        for [c, d] in edges.iter().skip(i + 1) {
            if apart(turn(a, b, c), turn(a, b, d)) && apart(turn(c, d, a), turn(c, d, b)) {
                return Err(Error::BadOutline);
            }
        }
    }
    for (i, hole) in rings.iter().enumerate().skip(1) {
        let Some(&(_, point)) = hole.first() else {
            return Err(Error::BadOutline);
        };
        for (j, ring) in rings.iter().enumerate() {
            if i != j && inside(ring, &point) != (j == 0) {
                return Err(Error::BadOutline);
            }
        }
    }
    Ok(())
}

/// Whether a ray from the point to the right crosses the ring an odd number of
/// times.
fn inside(ring: &Ring, point: &OutlinePoint) -> bool {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .filter(|((_, a), (_, b))| {
            (a.y > point.y) != (b.y > point.y)
                && point.x < a.x + (point.y - a.y) / (b.y - a.y) * (b.x - a.x)
        })
        .count()
        % 2
        == 1
}

/// Joins each hole to the outline by a cut there and back, which leaves one
/// ring to clip. The hole furthest right goes first, so that nothing not yet
/// joined lies between a hole and the ring to its right.
pub(crate) fn bridge(mut rings: Vec<Ring>) -> Result<Ring, Error> {
    let right = |ring: &Ring| ring.iter().fold(f64::NEG_INFINITY, |x, (_, p)| x.max(p.x));
    let mut joined = if rings.is_empty() {
        return Err(Error::BadOutline);
    } else {
        rings.remove(0)
    };
    rings.sort_by(|a, b| right(b).total_cmp(&right(a)));
    for hole in rings {
        let (start, from) = hole
            .iter()
            .enumerate()
            .max_by(|a, b| a.1 .1.x.total_cmp(&b.1 .1.x))
            .map(|(i, &(_, p))| (i, p))
            .ok_or(Error::BadOutline)?;
        let edges: Vec<[OutlinePoint; 2]> = joined
            .iter()
            .zip(joined.iter().cycle().skip(1))
            .map(|(&(_, a), &(_, b))| [a, b])
            .collect();
        // The nearest point of the ring straight to the right that the chosen
        // vertex can be joined to without crossing an edge.
        let to = joined
            .iter()
            .enumerate()
            .filter(|&(i, (_, p))| {
                p.x >= from.x
                    && opens_towards(&joined, i, &from)
                    && edges.iter().all(|[a, b]| {
                        let ends = [a, b]
                            .iter()
                            .any(|e| (e.x, e.y) == (p.x, p.y) || (e.x, e.y) == (from.x, from.y));
                        ends || turn(&from, p, a) * turn(&from, p, b) > 0.0
                            || turn(a, b, &from) * turn(a, b, p) > 0.0
                    })
            })
            .min_by(|a, b| {
                let far = |p: &OutlinePoint| (p.x - from.x).hypot(p.y - from.y);
                far(&a.1 .1).total_cmp(&far(&b.1 .1))
            })
            .map(|(i, _)| i)
            .ok_or(Error::BadOutline)?;
        let back = *joined.get(to).ok_or(Error::BadOutline)?;
        let around: Ring = hole
            .iter()
            .cycle()
            .skip(start)
            .take(hole.len() + 1)
            .copied()
            .chain([back])
            .collect();
        joined.splice(to + 1..to + 1, around);
    }
    Ok(joined)
}

/// Whether the ring's inside at vertex `i` faces `target`. A vertex that a cut
/// has already used is there twice, and only one of the two faces each way.
fn opens_towards(ring: &Ring, i: usize, target: &OutlinePoint) -> bool {
    let n = ring.len();
    let (Some((_, a)), Some((_, b)), Some((_, c))) = (
        ring.get((i + n - 1) % n),
        ring.get(i),
        ring.get((i + 1) % n),
    ) else {
        return false;
    };
    let after_in = turn(a, b, target) > 0.0;
    let before_out = turn(b, c, target) > 0.0;
    if turn(a, b, c) >= 0.0 {
        after_in && before_out
    } else {
        after_in || before_out
    }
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
pub(crate) fn triangulate(mut left: Ring) -> Result<Vec<[u32; 3]>, Error> {
    let mut triangles = Vec::new();
    while left.len() >= 3 {
        let n = left.len();
        let ear = (0..n).find_map(|i| {
            let (ia, a) = *left.get((i + n - 1) % n)?;
            let (ib, b) = *left.get(i)?;
            let (ic, c) = *left.get((i + 1) % n)?;
            if turn(&a, &b, &c) <= 0.0 {
                return None;
            }
            let blocked = left.iter().any(|(_, p)| {
                let is_corner = [a, b, c].iter().any(|k| k.x == p.x && k.y == p.y);
                !is_corner
                    && turn(&a, &b, p) >= 0.0
                    && turn(&b, &c, p) >= 0.0
                    && turn(&c, &a, p) >= 0.0
            });
            (!blocked).then_some((i, Some([ia, ib, ic])))
        });
        // Only when no ear is left is a point in line with its neighbours
        // dropped: taking it sooner would leave its walls without a face edge.
        let flat = || {
            (0..n).find_map(|i| {
                let (_, a) = left.get((i + n - 1) % n)?;
                let (_, b) = left.get(i)?;
                let (_, c) = left.get((i + 1) % n)?;
                (turn(a, b, c) == 0.0).then_some((i, None))
            })
        };
        let (i, triangle) = ear.or_else(flat).ok_or(Error::BadOutline)?;
        triangles.extend(triangle);
        left.remove(i);
    }
    if triangles.is_empty() {
        return Err(Error::BadOutline);
    }
    Ok(triangles)
}
