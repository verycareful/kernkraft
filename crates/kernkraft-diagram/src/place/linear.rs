// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `lin`: the children in one row or column, `sp` apart, shrunk along it to
//! fit, and in both directions where a child's height follows its width.

use super::{Placer, MOST_DEPTH};

/// Whether the algorithm stacks its children from the top or the bottom.
fn stacks(direction: &str) -> bool {
    matches!(direction, "fromT" | "fromB")
}

impl Placer<'_> {
    /// The share of the room left over that stands before the first child:
    /// half, unless a column of rows (or a row of columns) lines its nodes up
    /// at one side.
    fn lead(&self, node: usize, down: bool) -> f64 {
        let Some(parent) = self.nodes[node].parent else {
            return 0.5;
        };
        let algorithm = &self.nodes[parent].algorithm;
        let outer = stacks(algorithm.parameter("linDir").unwrap_or("fromL"));
        if algorithm.kind != "lin" || outer == down {
            return 0.5;
        }
        let name = if outer {
            "nodeHorzAlign"
        } else {
            "nodeVertAlign"
        };
        match algorithm.parameter(name) {
            Some("l" | "t") => 0.0,
            Some("r" | "b") => 1.0,
            _ => 0.5,
        }
    }

    /// The size a child of a row or column takes: what its constraints give
    /// and, for a row or column itself, what its own children take where they
    /// give nothing. A gap or a connector with no size of its own takes none.
    fn extent(&mut self, child: usize, room: (f64, f64), depth: usize) -> (f64, f64) {
        let nodes = self.nodes;
        let kind = nodes[child].algorithm.kind.as_str();
        let room = if matches!(kind, "sp" | "conn") {
            (0.0, 0.0)
        } else {
            room
        };
        let mut size = self.wanted(child, room);
        let unset = (
            self.values[child].get("w").is_none(),
            self.values[child].get("h").is_none(),
        );
        if kind == "lin" && (unset.0 || unset.1) {
            // Measuring applies the child's constraints, which laying it out
            // applies again.
            let held = self.values.clone();
            let taken = self.content(child, size, depth + 1);
            self.values = held;
            if unset.0 {
                size.0 = taken.0;
            }
            if unset.1 {
                size.1 = taken.1;
            }
        }
        size
    }

    /// What the children of a row or column take in all, before any shrinking.
    fn content(&mut self, node: usize, room: (f64, f64), depth: usize) -> (f64, f64) {
        let nodes = self.nodes;
        if depth > MOST_DEPTH || nodes[node].children.is_empty() {
            return (0.0, 0.0);
        }
        self.values[node].lengths.insert("w".to_owned(), room.0);
        self.values[node].lengths.insert("h".to_owned(), room.1);
        self.constrain(node);
        let down = stacks(nodes[node].algorithm.parameter("linDir").unwrap_or("fromL"));
        let gap = self.values[node].get("sp").unwrap_or(0.0);
        let mut along = gap * nodes[node].children.len().saturating_sub(1) as f64;
        let mut across = 0.0f64;
        for &child in &nodes[node].children {
            let (wide, tall) = self.extent(child, room, depth);
            let (size, broad) = if down { (tall, wide) } else { (wide, tall) };
            along += size;
            across = across.max(broad);
        }
        if down {
            (across, along)
        } else {
            (along, across)
        }
    }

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
        let down = stacks(direction);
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
            let (wide, tall) = self.extent(child, (width, height), depth);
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
        let mut at = (length - total * along) * self.lead(node, down);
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
