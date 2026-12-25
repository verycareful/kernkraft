// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `lin`: the children in one row or column, `sp` apart, shrunk along it to
//! fit, and in both directions where a child's height follows its width.

use super::Placer;

impl Placer<'_> {
    pub(super) fn linear(
        &mut self,
        node: usize,
        width: f64,
        height: f64,
        depth: usize,
    ) -> (f64, f64) {
        let nodes = self.nodes;
        let children = &nodes[node].children;
        let direction = nodes[node].algorithm.parameter("linDir").unwrap_or("fromL");
        let down = matches!(direction, "fromT" | "fromB");
        let backwards = matches!(direction, "fromR" | "fromB");
        let across = nodes[node].algorithm.parameter(if down {
            "nodeHorzAlign"
        } else {
            "nodeVertAlign"
        });
        // Sizes along the row and across it.
        let mut sizes = Vec::with_capacity(children.len());
        let mut linked = false;
        for &child in children {
            let kind = nodes[child].algorithm.kind.as_str();
            // A gap or a connector with no size of its own takes none.
            let room = if matches!(kind, "sp" | "conn") {
                (0.0, 0.0)
            } else {
                (width, height)
            };
            let (wide, tall) = self.wanted(child, room);
            self.child(child, wide.abs(), tall.abs(), depth);
            linked |= self.values[child].linked && !self.is_transition(child);
            sizes.push(if down { (tall, wide) } else { (wide, tall) });
        }
        let (length, breadth) = if down {
            (height, width)
        } else {
            (width, height)
        };
        let gap = self.values[node].get("sp").unwrap_or(0.0);
        let gaps = gap * children.len().saturating_sub(1) as f64;
        let total: f64 = sizes.iter().map(|s| s.0).sum::<f64>() + gaps;
        let widest = sizes.iter().map(|s| s.1).fold(0.0, f64::max);
        let fits = |room: f64, size: f64| if size > room { room / size } else { 1.0 };
        let (mut along, mut over) = (fits(length, total), fits(breadth, widest));
        if linked {
            along = along.min(over);
            over = along;
        }
        let mut at = (length - total * along) / 2.0;
        let mut before = (0.0, 0.0);
        for (&child, &(size, broad)) in children.iter().zip(&sizes) {
            let (sx, sy) = if down { (over, along) } else { (along, over) };
            self.scale(child, sx, sy);
            let (size, broad) = (size * along, broad * over);
            let side = match across {
                Some("t" | "l") => 0.0,
                Some("b" | "r") => breadth - broad,
                _ => (breadth - broad) / 2.0,
            };
            let start = if backwards { length - at - size } else { at };
            let frame = &mut self.frames[child];
            let (x, y, wide, tall) = if down {
                (side, start, broad, size)
            } else {
                (start, side, size, broad)
            };
            // A negative size is a gap that draws neighbours together.
            (frame.x, frame.y) = (x, y);
            (frame.width, frame.height) = (wide.abs(), tall.abs());
            self.customise(child, before);
            before = (wide, tall);
            at += size + gap * along;
        }
        (width, height)
    }
}
