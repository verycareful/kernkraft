// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `composite`: each child stands where its constraints put it, and what they
//! take together is centred.

use super::Placer;
use crate::layout::Algorithm;

/// Room that differs by less than this is the same.
const SLACK: f64 = 1.001;

/// The room a composite uses of `width` by `height`: the largest box of its
/// aspect ratio (`ar`) within it.
pub(super) fn aspect(algorithm: &Algorithm, width: f64, height: f64) -> (f64, f64) {
    match algorithm.number("ar").filter(|&r| r > 0.0) {
        Some(ratio) if algorithm.kind == "composite" => {
            let wide = width.min(height * ratio);
            (wide, wide / ratio)
        }
        _ => (width, height),
    }
}

impl Placer<'_> {
    pub(super) fn composite(
        &mut self,
        node: usize,
        width: f64,
        height: f64,
        depth: usize,
    ) -> (f64, f64) {
        let nodes = self.nodes;
        let mut low = (f64::INFINITY, f64::INFINITY);
        let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &child in &nodes[node].children {
            let (wide, tall) = self.wanted(child, (width, height));
            let values = &self.values[child];
            // An edge or a size is moved by what is named after it with `Off`.
            let offset = |name: &str| values.get(&format!("{name}Off")).unwrap_or(0.0);
            let edge = |name: &str| values.get(name).map(|v| v + offset(name));
            // Two edges, or an edge and the middle, give a size too.
            // A size nothing names runs from its low edge to the far side of
            // the composite.
            let size = |own: &str, low: &str, high: &str, middle: &str, else_: f64, room: f64| {
                let given = match (edge(low), edge(high), values.get(middle)) {
                    _ if values.get(own).is_some() => else_,
                    (Some(l), Some(r), _) => r - l,
                    (Some(l), None, Some(c)) => (c - l) * 2.0,
                    (None, Some(r), Some(c)) => (r - c) * 2.0,
                    (Some(l), None, None) if l > 0.0 && l < room => else_.min(room - l),
                    _ => else_,
                };
                given + offset(own)
            };
            let wide = size("w", "l", "r", "ctrX", wide, width);
            let tall = size("h", "t", "b", "ctrY", tall, height);
            let start = |low: &str, high: &str, middle: &str, offset: &str, size: f64| {
                let at = edge(low)
                    .or_else(|| edge(high).map(|r| r - size))
                    .or_else(|| values.get(middle).map(|c| c - size / 2.0))
                    .unwrap_or(0.0);
                at + values.get(offset).unwrap_or(0.0)
            };
            let x = start("l", "r", "ctrX", "ctrXOff", wide);
            let y = start("t", "b", "ctrY", "ctrYOff", tall);
            self.child(child, wide.max(0.0), tall.max(0.0), depth);
            self.frames[child].x = x;
            self.frames[child].y = y;
            if nodes[child].algorithm.kind != "conn" {
                low = (low.0.min(x), low.1.min(y));
                high = (high.0.max(x + wide), high.1.max(y + tall));
            }
        }
        if low.0 > high.0 {
            return (width, height);
        }
        let (wide, tall) = (high.0 - low.0, high.1 - low.1);
        let mut scale = 1.0;
        if wide > width * SLACK || tall > height * SLACK {
            scale = (width / wide).min(height / tall);
        }
        let shift = (
            (width - wide * scale) / 2.0 - low.0 * scale,
            (height - tall * scale) / 2.0 - low.1 * scale,
        );
        let mut before = (0.0, 0.0);
        for &child in &nodes[node].children {
            if scale < 1.0 {
                self.scale(child, scale, scale);
                let frame = &mut self.frames[child];
                frame.x *= scale;
                frame.y *= scale;
                frame.width *= scale;
                frame.height *= scale;
            }
            self.frames[child].x += shift.0;
            self.frames[child].y += shift.1;
            let size = (self.frames[child].width, self.frames[child].height);
            self.customise(child, before);
            before = size;
        }
        (width, height)
    }
}
