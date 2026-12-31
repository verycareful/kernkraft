// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `hierRoot` and `hierChild`: a node's shape beside its children's trees.
//! Trees keep their natural sizes here and are shrunk as one by what holds
//! them.

use super::Placer;

impl Placer<'_> {
    /// Lays a child out at its natural size: a tree takes what it needs.
    fn natural(&mut self, child: usize, room: (f64, f64), depth: usize) {
        let (wide, tall) = self.wanted(child, room);
        let content = self.layout(child, wide, tall, depth + 1);
        let (wide, tall) = if self.is_tree(child) {
            content
        } else {
            (wide, tall)
        };
        self.frames[child].width = wide;
        self.frames[child].height = tall;
    }

    /// Where a tree's own shape is, across the direction `down`, for centring
    /// a parent over its children.
    fn anchor(&self, child: usize, down: bool) -> f64 {
        let frame = &self.frames[child];
        let start = if down { frame.x } else { frame.y };
        // What is no tree is one shape, however many it is made of.
        let own = self
            .is_tree(child)
            .then(|| {
                self.nodes[child]
                    .children
                    .iter()
                    .copied()
                    .find(|&c| !self.is_tree(c) && !self.is_transition(c))
            })
            .flatten();
        start
            + own.map_or_else(
                || {
                    if down {
                        frame.width / 2.0
                    } else {
                        frame.height / 2.0
                    }
                },
                |own| {
                    let own = &self.frames[own];
                    if down {
                        own.x + own.width / 2.0
                    } else {
                        own.y + own.height / 2.0
                    }
                },
            )
    }

    pub(super) fn hierarchy_children(
        &mut self,
        node: usize,
        width: f64,
        height: f64,
        depth: usize,
    ) -> (f64, f64) {
        let nodes = self.nodes;
        let algorithm = &nodes[node].algorithm;
        let direction = algorithm.parameter("linDir").unwrap_or("fromL");
        let down = matches!(direction, "fromT" | "fromB");
        let backwards = matches!(direction, "fromR" | "fromB");
        let align = algorithm.parameter("chAlign");
        let (items, lines): (Vec<usize>, Vec<usize>) = nodes[node]
            .children
            .iter()
            .partition(|&&c| nodes[c].algorithm.kind != "conn");
        for &item in &items {
            self.natural(item, (width, height), depth);
        }
        for &line in &lines {
            self.layout(line, 0.0, 0.0, depth + 1);
        }
        let gap = self.values[node].get("sibSp").unwrap_or(0.0);
        let along = |placer: &Placer<'_>, item: usize| {
            let frame = &placer.frames[item];
            if down {
                (frame.height, frame.width)
            } else {
                (frame.width, frame.height)
            }
        };
        let total: f64 = items.iter().map(|&i| along(self, i).0).sum::<f64>()
            + gap * items.len().saturating_sub(1) as f64;
        let widest = items.iter().map(|&i| along(self, i).1).fold(0.0, f64::max);
        let mut at = 0.0;
        let mut before = (0.0, 0.0);
        for &item in &items {
            let (size, broad) = along(self, item);
            let side = match align {
                Some("r" | "b") => widest - broad,
                Some("l" | "t") => 0.0,
                // Trees side by side hang from one line.
                _ if !down => 0.0,
                _ => (widest - broad) / 2.0,
            };
            let start = if backwards { total - at - size } else { at };
            let frame = &mut self.frames[item];
            (frame.x, frame.y) = if down { (side, start) } else { (start, side) };
            let size_now = (frame.width, frame.height);
            self.customise(item, before);
            before = size_now;
            at += size + gap;
        }
        if down {
            (widest, total)
        } else {
            (total, widest)
        }
    }

    pub(super) fn hierarchy_root(
        &mut self,
        node: usize,
        width: f64,
        height: f64,
        depth: usize,
    ) -> (f64, f64) {
        let nodes = self.nodes;
        let algorithm = &nodes[node].algorithm;
        let align = algorithm.parameter("hierAlign").unwrap_or("tCtrCh");
        let (trees, own): (Vec<usize>, Vec<usize>) =
            nodes[node].children.iter().partition(|&&c| self.is_tree(c));
        for &child in own.iter().chain(&trees) {
            self.natural(child, (width, height), depth);
        }
        let Some(&root) = own.first() else {
            return (width, height);
        };
        let gap = self.values[node].get("sp").unwrap_or(0.0);
        let offset = self.values[node].get("alignOff").unwrap_or(0.0);
        // The side of the children the node's shape stands on.
        let side = align.chars().next().unwrap_or('t');
        let down = matches!(side, 't' | 'b');
        let rest = &align[side.len_utf8()..];
        let (root_wide, root_tall) = (self.frames[root].width, self.frames[root].height);
        for &tree in &trees {
            let (wide, tall) = (self.frames[tree].width, self.frames[tree].height);
            if wide <= 0.0 && tall <= 0.0 {
                continue;
            }
            let across = |root_size: f64, size: f64, anchors: Option<f64>| match rest {
                "L" | "T" => offset * root_size,
                "R" | "B" => root_size - offset * root_size - size,
                "CtrCh" => root_size / 2.0 - anchors.unwrap_or(size / 2.0),
                _ => (root_size - size) / 2.0,
            };
            let anchors = self.first_and_last(tree, down);
            let (x, y) = if down {
                let below = if side == 't' {
                    root_tall + gap
                } else {
                    -gap - tall
                };
                (across(root_wide, wide, anchors), below)
            } else {
                let beside = if side == 'l' {
                    root_wide + gap
                } else {
                    -gap - wide
                };
                (beside, across(root_tall, tall, anchors))
            };
            self.frames[tree].x = x;
            self.frames[tree].y = y;
        }
        self.frames[root].x = 0.0;
        self.frames[root].y = 0.0;
        // Moved so that nothing stands before the start of the box.
        let shown: Vec<usize> = nodes[node]
            .children
            .iter()
            .copied()
            .filter(|&c| self.frames[c].width > 0.0 || self.frames[c].height > 0.0)
            .collect();
        let low = shown.iter().fold((0.0_f64, 0.0_f64), |low, &c| {
            (low.0.min(self.frames[c].x), low.1.min(self.frames[c].y))
        });
        let mut high = (0.0_f64, 0.0_f64);
        for &child in &nodes[node].children {
            let frame = &mut self.frames[child];
            frame.x -= low.0;
            frame.y -= low.1;
            if shown.contains(&child) {
                high = (
                    high.0.max(frame.x + frame.width),
                    high.1.max(frame.y + frame.height),
                );
            }
        }
        for &child in &own {
            let size = (self.frames[child].width, self.frames[child].height);
            self.customise(child, size);
        }
        high
    }

    /// The middle between the shapes of a children's container's first and
    /// last trees, from the container's start.
    fn first_and_last(&self, container: usize, down: bool) -> Option<f64> {
        let trees: Vec<usize> = self.nodes[container]
            .children
            .iter()
            .copied()
            .filter(|&c| self.nodes[c].algorithm.kind != "conn")
            .collect();
        let first = self.anchor(*trees.first()?, down);
        let last = self.anchor(*trees.last()?, down);
        Some((first + last) / 2.0)
    }
}
