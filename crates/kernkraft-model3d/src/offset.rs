// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Moving an outline's edges in or out, which bevels and contours start from.

use crate::extrude::{check_rings, number, Ring};
use crate::{Error, OutlinePoint};

/// An outline and its holes.
#[derive(Debug, Clone, PartialEq)]
pub struct Outlines {
    pub outline: Vec<OutlinePoint>,
    pub holes: Vec<Vec<OutlinePoint>>,
}

/// Moves every edge `inward`, into the solid, by that distance (out of it when
/// negative), with mitred corners: the outline shrinks as its holes grow. The
/// outline comes back clockwise on the canvas and the holes the other way, each
/// with its points in step with the other's. A distance at which an edge would
/// turn round or two edges cross is refused.
pub fn offset(
    outline: &[OutlinePoint],
    holes: &[Vec<OutlinePoint>],
    inward: f64,
) -> Result<Outlines, Error> {
    let (_, rings) = number(outline, holes)?;
    check_rings(&rings)?;
    let moved = rings
        .iter()
        .map(|ring| moved_ring(ring, inward))
        .collect::<Result<Vec<_>, _>>()?;
    check_rings(&moved)?;
    let mut moved = moved
        .into_iter()
        .map(|ring| ring.into_iter().map(|(_, p)| p).collect::<Vec<_>>());
    let outline = moved.next().ok_or(Error::BadOutline)?;
    Ok(Outlines {
        outline,
        holes: moved.collect(),
    })
}

fn moved_ring(ring: &Ring, inward: f64) -> Result<Ring, Error> {
    // The unit normal of each edge, pointing into the solid.
    let normals = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|((_, a), (_, b))| {
            let (x, y) = (b.x - a.x, b.y - a.y);
            let length = x.hypot(y);
            (length > 0.0)
                .then_some((-y / length, x / length))
                .ok_or(Error::BadOutline)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let before = normals.iter().cycle().skip(normals.len() - 1);
    let moved = ring
        .iter()
        .zip(before.zip(&normals))
        .map(|(&(index, p), (a, b))| {
            let spread = 1.0 + a.0 * b.0 + a.1 * b.1;
            // A corner that doubles back has no mitre.
            if spread <= f64::EPSILON {
                return Err(Error::BadOutline);
            }
            let point = OutlinePoint {
                x: p.x + inward * (a.0 + b.0) / spread,
                y: p.y + inward * (a.1 + b.1) / spread,
                smooth: p.smooth,
            };
            Ok((index, point))
        })
        .collect::<Result<Ring, Error>>()?;
    let turned_round = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .zip(moved.iter().zip(moved.iter().cycle().skip(1)))
        .any(|(((_, a), (_, b)), ((_, c), (_, d)))| {
            (b.x - a.x) * (d.x - c.x) + (b.y - a.y) * (d.y - c.y) < 0.0
        });
    if turned_round {
        return Err(Error::BadOutline);
    }
    Ok(moved)
}

/// A bevel is no wider than half the shape, taken as half the shorter side of
/// the outline's extent.
pub fn bevel_width(outline: &[OutlinePoint], requested: f64) -> f64 {
    let side = |value: fn(&OutlinePoint) -> f64| {
        let low = outline.iter().map(value).fold(f64::INFINITY, f64::min);
        let high = outline.iter().map(value).fold(f64::NEG_INFINITY, f64::max);
        (high - low).max(0.0)
    };
    let half = side(|p| p.x).min(side(|p| p.y)) / 2.0;
    requested.min(half).max(0.0)
}
