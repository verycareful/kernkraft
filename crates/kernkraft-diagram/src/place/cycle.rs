// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `cycle`: the children at equal angles round a circle, clockwise from the
//! top, the first in the middle where `ctrShpMap` says so. Neighbours stand
//! `sibSp` apart, and the whole is shrunk to fit.

use super::{Circle, Placer};

/// How far the middles of two boxes stand apart, at least, along the unit
/// direction `way` for the boxes not to cover each other.
fn clearance(a: (f64, f64), b: (f64, f64), way: (f64, f64)) -> f64 {
    let along = |half: f64, part: f64| half / part.abs().max(f64::MIN_POSITIVE);
    along((a.0 + b.0) / 2.0, way.0).min(along((a.1 + b.1) / 2.0, way.1))
}

/// The radius that keeps every two neighbours `gap` apart, for boxes of
/// differing sizes at angles `start` + n * `step`, in degrees.
fn mixed_radius(sizes: &[(f64, f64)], start: f64, step: f64, full: bool, gap: f64) -> f64 {
    let at = |n: usize| {
        let angle = (start + n as f64 * step).to_radians();
        (angle.sin(), -angle.cos())
    };
    let pairs = if full {
        sizes.len()
    } else {
        sizes.len().saturating_sub(1)
    };
    (0..pairs)
        .filter_map(|n| {
            let (from, to) = (at(n), at(n + 1));
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let chord = dx.hypot(dy);
            let way = (dx / chord, dy / chord);
            let apart = clearance(sizes[n], sizes[(n + 1) % sizes.len()], way) + gap;
            (chord > 0.0).then_some(apart / chord)
        })
        .fold(0.0, f64::max)
}

impl Placer<'_> {
    pub(super) fn cycle(
        &mut self,
        node: usize,
        width: f64,
        height: f64,
        depth: usize,
    ) -> (f64, f64) {
        let nodes = self.nodes;
        let algorithm = &nodes[node].algorithm;
        let start = algorithm.number("stAng").unwrap_or(0.0);
        let span = algorithm.number("spanAng").unwrap_or(360.0);
        let turns = algorithm.parameter("rotPath") == Some("alongPath");
        let (mut ring, others): (Vec<usize>, Vec<usize>) = nodes[node]
            .children
            .iter()
            .partition(|&&c| !self.is_transition(c));
        let centre = (algorithm.parameter("ctrShpMap") == Some("fNode") && !ring.is_empty())
            .then(|| ring.remove(0));
        for &child in ring.iter().chain(centre.iter()) {
            let (wide, tall) = self.wanted(child, (width, height));
            self.child(child, wide, tall, depth);
        }
        let size = |placer: &Placer<'_>, child: usize| {
            (placer.frames[child].width, placer.frames[child].height)
        };
        let item = ring.first().map_or((0.0, 0.0), |&c| size(self, c));
        let gap = self.values[node].get("sibSp").unwrap_or(0.0);
        let count = ring.len();
        let full = span.abs() >= 360.0;
        let steps = if full { count } else { count.saturating_sub(1) };
        let step = span / steps.max(1) as f64;
        let half = (step.abs() / 2.0).to_radians().sin();
        let mut radius = if count > 1 && half > 0.0 {
            (item.0 + gap) / (2.0 * half)
        } else {
            0.0
        };
        let sizes: Vec<(f64, f64)> = ring.iter().map(|&c| size(self, c)).collect();
        if count > 1 && sizes.iter().any(|&s| s != item) {
            radius = mixed_radius(&sizes, start, step, full, gap);
        }
        if let Some(centre) = centre {
            radius = radius.max((size(self, centre).0 + item.0) / 2.0 + gap);
        }
        // Places are first made about the circle's middle.
        for (at, &child) in ring.iter().enumerate() {
            let angle = (start + at as f64 * step).to_radians();
            let frame = &mut self.frames[child];
            frame.x = radius * angle.sin() - frame.width / 2.0;
            frame.y = -radius * angle.cos() - frame.height / 2.0;
            frame.rotation = if turns {
                (start + at as f64 * step).rem_euclid(360.0)
            } else {
                0.0
            };
        }
        if let Some(centre) = centre {
            let frame = &mut self.frames[centre];
            frame.x = -frame.width / 2.0;
            frame.y = -frame.height / 2.0;
        }
        let all: Vec<usize> = centre.into_iter().chain(ring.iter().copied()).collect();
        let mut low = (f64::INFINITY, f64::INFINITY);
        let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &child in &all {
            let frame = &self.frames[child];
            low = (low.0.min(frame.x), low.1.min(frame.y));
            high = (
                high.0.max(frame.x + frame.width),
                high.1.max(frame.y + frame.height),
            );
        }
        if low.0 > high.0 {
            return (width, height);
        }
        let (wide, tall) = (high.0 - low.0, high.1 - low.1);
        let scale = (width / wide.max(f64::MIN_POSITIVE))
            .min(height / tall.max(f64::MIN_POSITIVE))
            .min(1.0);
        if span > 0.0 {
            let circle = Circle {
                x: (width - wide * scale) / 2.0 - low.0 * scale,
                y: (height - tall * scale) / 2.0 - low.1 * scale,
                radius: radius * scale,
            };
            self.circles.insert(node, circle);
        }
        let mut before = (0.0, 0.0);
        for &child in &all {
            self.scale(child, scale, scale);
            let frame = &mut self.frames[child];
            frame.x = (frame.x - low.0) * scale + (width - wide * scale) / 2.0;
            frame.y = (frame.y - low.1) * scale + (height - tall * scale) / 2.0;
            frame.width *= scale;
            frame.height *= scale;
            let size = (frame.width, frame.height);
            self.customise(child, before);
            before = size;
        }
        for &child in &others {
            let (wide, tall) = self.wanted(child, (0.0, 0.0));
            self.child(child, wide * scale, tall * scale, depth);
        }
        (width, height)
    }
}
