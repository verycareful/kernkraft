// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `lin`: the children in one row or column, `sp` apart, shrunk along it to
//! fit, and in both directions where a child's height follows its width.

use super::{Placer, MOST_DEPTH};
use crate::layout::{Operator, Relation};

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

    /// Whether the node may be wider than it was given: a row whose rules let
    /// its width run on, or a column that keeps one child at least as wide as
    /// such a row.
    fn widens(&self, node: usize, depth: usize) -> bool {
        if depth > MOST_DEPTH || self.nodes[node].algorithm.kind != "lin" {
            return false;
        }
        let endless = self.nodes[node]
            .rules
            .iter()
            .any(|r| r.kind == "w" && r.endless);
        // Each child is looked into once, however many constraints name it:
        // once for each would multiply at every level down.
        endless
            || self.nodes[node].children.iter().any(|&child| {
                let named = self.nodes[node].constraints.iter().any(|c| {
                    c.kind == "w"
                        && c.operator == Operator::AtLeast
                        && c.from_name.as_deref() == Some(self.nodes[child].name.as_str())
                });
                named && self.widens(child, depth + 1)
            })
    }

    /// The size a child of a row or column starts from: what it was given,
    /// and, for a row or column itself, what its own children take where
    /// nothing was given. A gap or a connector with no size of its own takes
    /// none.
    fn start(&mut self, child: usize, room: (f64, f64), depth: usize) -> (f64, f64) {
        let nodes = self.nodes;
        let kind = nodes[child].algorithm.kind.as_str();
        let room = if matches!(kind, "sp" | "conn") {
            (0.0, 0.0)
        } else {
            room
        };
        let mut size = self.given(child, room);
        let unset = (
            self.values[child].get("w").is_none(),
            self.values[child].get("h").is_none(),
        );
        let wider = self.widens(child, depth);
        if kind == "lin" && (unset.0 || unset.1 || wider) {
            // Measuring applies the child's constraints, which laying it out
            // applies again.
            let held = self.values.clone();
            let taken = self.content(child, size, depth + 1);
            self.values = held;
            if unset.0 {
                size.0 = taken.0;
            } else if wider {
                size.0 = size.0.max(taken.0);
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
            let start = self.start(child, room, depth);
            let (wide, tall) = self.own(child, start);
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

    /// Keeps a child said to be as tall or as wide as another so, where that
    /// other's own word on its shape changed it across the row or column.
    /// The sizes are turned as the row's are: along, then across.
    fn equalise(&self, node: usize, sizes: &mut [(f64, f64)], down: bool) {
        let across = if down { "w" } else { "h" };
        let children = &self.nodes[node].children;
        let named = |child: usize, name: &str| self.nodes[child].name.as_str() == name;
        for constraint in &self.nodes[node].constraints {
            let least = constraint.operator == Operator::AtLeast;
            let equal = constraint.operator == Operator::Equal;
            let binds = (equal || least)
                && constraint.relation == Relation::Child
                && constraint.from_relation == Relation::Child
                && constraint.kind == across
                && constraint.from_kind.as_deref() == Some(across);
            let (true, Some(name), Some(from)) = (binds, &constraint.name, &constraint.from_name)
            else {
                continue;
            };
            let Some(source) = children.iter().position(|&c| named(c, from)) else {
                continue;
            };
            let value = sizes[source].1 * constraint.factor;
            for (target, &child) in children.iter().enumerate() {
                if named(child, name) {
                    sizes[target].1 = if least {
                        sizes[target].1.max(value)
                    } else {
                        value
                    };
                }
            }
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
        let turned = |(wide, tall): (f64, f64)| if down { (tall, wide) } else { (wide, tall) };
        let mut starts = Vec::with_capacity(children.len());
        let mut sizes = Vec::with_capacity(children.len());
        let mut linked = false;
        for &child in children {
            let start = self.start(child, (width, height), depth);
            starts.push(turned(start));
            sizes.push(turned(self.own(child, start)));
            // Shrinking along the row or column shrinks across only where
            // the size across follows the one along.
            let values = &self.values[child];
            let follows = if down {
                values.width_follows
            } else {
                values.height_follows
            };
            linked |= follows && !self.is_transition(child);
        }
        let (length, breadth) = turned((width, height));
        // A row whose transitions are its spaces takes no other.
        let spaced = children
            .iter()
            .any(|&c| self.is_transition(c) && nodes[c].algorithm.kind == "sp");
        let gap = self.values[node]
            .get("sp")
            .filter(|_| !spaced)
            .unwrap_or(0.0);
        let gaps = gap * children.len().saturating_sub(1) as f64;
        let total: f64 = sizes.iter().map(|s| s.0).sum::<f64>() + gaps;
        let widest = sizes.iter().map(|s| s.1).fold(0.0, f64::max);
        let fits = |room: f64, size: f64| if size > room { room / size } else { 1.0 };
        let (mut along, mut over) = (fits(length, total), fits(breadth, widest));
        if linked {
            along = along.min(over);
            over = along;
        }
        // Each child's own word on its shape holds for the shrunk size.
        let mut shrunk: Vec<(f64, f64)> = children
            .iter()
            .zip(&sizes)
            .zip(&starts)
            .map(|((&child, &(size, _)), &(_, broad))| {
                // `turned` is its own reverse.
                turned(self.own(child, turned((size * along, broad * over))))
            })
            .collect();
        self.equalise(node, &mut shrunk, down);
        // The nodes line up with each other, and together stand in the middle.
        let group = children
            .iter()
            .zip(&shrunk)
            .filter(|(&child, _)| !self.is_transition(child))
            .map(|(_, s)| s.1.abs())
            .fold(0.0, f64::max);
        let edge = (breadth - group) / 2.0;
        let mut at = (length - total * along) * self.lead(node, down);
        let mut before = (0.0, 0.0);
        for (&child, &(size, broad)) in children.iter().zip(&shrunk) {
            let side = match across {
                Some("t" | "l") => edge,
                Some("b" | "r") => edge + group - broad.abs(),
                _ => (breadth - broad.abs()) / 2.0,
            };
            let start = if backwards { length - at - size } else { at };
            let (x, y) = turned((start, side));
            let (wide, tall) = turned((size, broad));
            // A negative size is a gap that draws neighbours together.
            self.child(child, wide.abs(), tall.abs(), depth);
            let frame = &mut self.frames[child];
            (frame.x, frame.y) = (x, y);
            self.customise(child, before);
            before = (wide, tall);
            at += size + gap * along;
        }
        (width, height)
    }
}
