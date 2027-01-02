// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `pyra`: levels of equal height, each as wide as the pyramid is at its foot.

use super::Placer;

/// A preset adjustment's whole (20.1.9).
const ADJUSTMENT: f64 = 100_000.0;

impl Placer<'_> {
    pub(super) fn pyramid(
        &mut self,
        node: usize,
        width: f64,
        height: f64,
        depth: usize,
    ) -> (f64, f64) {
        let nodes = self.nodes;
        // The point of the pyramid is at the end the levels do not start from.
        let upside_down = nodes[node].algorithm.parameter("linDir") == Some("fromT");
        let levels: Vec<usize> = nodes[node]
            .children
            .iter()
            .copied()
            .filter(|&c| !self.is_transition(c))
            .collect();
        let count = levels.len();
        if count == 0 {
            return (width, height);
        }
        let tall = height / count as f64;
        let slope = width / (2.0 * count as f64);
        for (at, &level) in levels.iter().enumerate() {
            // Counted from the point.
            let rank = if upside_down { count - at } else { at + 1 };
            let wide = width * rank as f64 / count as f64;
            self.child(level, wide, tall, depth);
            let place = if upside_down { count - rank } else { rank - 1 };
            let adjustment = slope / wide.min(tall).max(f64::MIN_POSITIVE) * ADJUSTMENT;
            self.frames[level].x = (width - wide) / 2.0;
            self.frames[level].y = place as f64 * tall;
            let mut next = vec![level];
            while let Some(one) = next.pop() {
                if nodes[one].shape.preset.as_deref() == Some("trapezoid") {
                    self.frames[one].adjustment = Some(adjustment);
                    if upside_down {
                        self.frames[one].rotation = 180.0;
                    }
                }
                next.extend_from_slice(&nodes[one].children);
            }
        }
        (width, height)
    }
}
