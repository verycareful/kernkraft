// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `cycle`: the children at equal angles round a circle, clockwise from the
//! top, the first in the middle where `ctrShpMap` says so. Neighbours stand
//! `sibSp` apart, and the whole is shrunk to fit.

use super::Placer;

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
