// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Where each layout node stands. Constraints give sizes relative to what
//! holds them, and each algorithm (21.4.7.1) arranges its children and
//! shrinks them to fit. Lengths are in points.

mod composite;
mod connector;
mod constraint;
mod cycle;
mod hierarchy;
mod linear;
mod pyramid;
mod snake;

use std::collections::HashMap;

use crate::data::{DataModel, PointKind};
use crate::expand::{PresNode, Tree};

pub(crate) use connector::Line;

/// Deeper than [`crate::expand`] nests.
const MOST_DEPTH: usize = 128;

/// A node's box in its parent's space.
#[derive(Debug, Clone, Default)]
pub(crate) struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Degrees clockwise about the middle.
    pub rotation: f64,
    /// What a connector's node draws.
    pub line: Option<Line>,
    /// An adjustment the algorithm sets, in place of the layout's.
    pub adjustment: Option<f64>,
    /// The adjustments of a connector drawn as a circular arrow.
    pub arc: Option<Arc>,
}

/// A circular arrow's adjustments, in the preset's units.
pub(crate) type Arc = [i64; 5];

/// The circle a cycle's nodes stand on, in the cycle node's box.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Circle {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
}

impl Frame {
    pub fn middle(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// What the constraints set on one node.
#[derive(Debug, Clone, Default)]
pub(crate) struct Values {
    pub lengths: HashMap<String, f64>,
    /// The largest size the text may take, in points.
    pub font: Option<f64>,
    /// Margins that are a share of the size the text takes.
    pub margins: HashMap<String, f64>,
    /// Nodes of one group take the same text size.
    pub group: Option<usize>,
    /// Whether the width follows the height, so that shrinking the height
    /// shrinks both.
    pub width_follows: bool,
    /// Whether the height follows the width.
    pub height_follows: bool,
}

impl Values {
    pub fn get(&self, name: &str) -> Option<f64> {
        self.lengths.get(name).copied()
    }
}

pub(crate) struct Placer<'a> {
    pub data: &'a DataModel,
    pub nodes: &'a [PresNode],
    pub values: Vec<Values>,
    pub frames: Vec<Frame>,
    /// The next text size group.
    pub groups: usize,
    /// The circles of the cycles that run clockwise, by their nodes.
    pub circles: HashMap<usize, Circle>,
}

impl<'a> Placer<'a> {
    pub fn new(data: &'a DataModel, tree: &'a Tree) -> Placer<'a> {
        Placer {
            data,
            nodes: &tree.nodes,
            values: vec![Values::default(); tree.nodes.len()],
            frames: vec![Frame::default(); tree.nodes.len()],
            groups: 0,
            circles: HashMap::new(),
        }
    }

    /// Places the whole diagram in a box of this size.
    pub fn run(&mut self, width: f64, height: f64) {
        let (wide, high) = self.layout(0, width, height, 0);
        self.frames[0] = Frame {
            width,
            height,
            ..Frame::default()
        };
        self.fit(0, (wide, high), (width, height));
        self.connect();
    }

    /// Places the children of `node`, which is given this room, and answers
    /// the size they take.
    pub fn layout(&mut self, node: usize, width: f64, height: f64, depth: usize) -> (f64, f64) {
        if depth > MOST_DEPTH {
            return (width, height);
        }
        let nodes = self.nodes;
        let algorithm = &nodes[node].algorithm;
        let (room, (width, height)) =
            ((width, height), composite::aspect(algorithm, width, height));
        self.values[node].lengths.insert("w".to_owned(), width);
        self.values[node].lengths.insert("h".to_owned(), height);
        self.constrain(node);
        if nodes[node].children.is_empty() {
            // A tree with no branches takes no room.
            return if self.is_tree(node) {
                (0.0, 0.0)
            } else {
                (width, height)
            };
        }
        let taken = match algorithm.kind.as_str() {
            "lin" => self.linear(node, width, height, depth),
            "snake" => self.snake(node, width, height, depth),
            "cycle" => self.cycle(node, width, height, depth),
            "pyra" => self.pyramid(node, width, height, depth),
            "hierChild" => self.hierarchy_children(node, width, height, depth),
            "hierRoot" => self.hierarchy_root(node, width, height, depth),
            "conn" => {
                for &child in &nodes[node].children {
                    self.layout(child, width, height, depth + 1);
                }
                (width, height)
            }
            _ => self.composite(node, width, height, depth),
        };
        // What keeps to its aspect ratio stands in the middle of its room.
        let spare = ((room.0 - width) / 2.0, (room.1 - height) / 2.0);
        if spare.0 > 0.0 || spare.1 > 0.0 {
            for &child in &nodes[node].children {
                self.frames[child].x += spare.0;
                self.frames[child].y += spare.1;
            }
        }
        taken
    }

    /// Whether the node's children stand in their natural sizes, to be shrunk
    /// together by what holds the tree.
    fn is_tree(&self, node: usize) -> bool {
        matches!(
            self.nodes[node].algorithm.kind.as_str(),
            "hierChild" | "hierRoot"
        )
    }

    /// Shrinks a tree's content into the room `node` was given.
    pub fn fit(&mut self, node: usize, content: (f64, f64), room: (f64, f64)) {
        if !self.is_tree(node) || content.0 <= 0.0 || content.1 <= 0.0 {
            return;
        }
        let scale = (room.0 / content.0).min(room.1 / content.1);
        self.scale(node, scale, scale);
        let shift = (
            (room.0 - content.0 * scale) / 2.0,
            (room.1 - content.1 * scale) / 2.0,
        );
        for &child in &self.nodes[node].children {
            self.frames[child].x += shift.0;
            self.frames[child].y += shift.1;
        }
    }

    /// Lays `child` out in a room of this size, its own box included.
    pub fn child(&mut self, child: usize, width: f64, height: f64, depth: usize) {
        let content = self.layout(child, width, height, depth + 1);
        self.frames[child].width = width;
        self.frames[child].height = height;
        self.fit(child, content, (width, height));
    }

    /// Scales everything below `node`.
    pub fn scale(&mut self, node: usize, x: f64, y: f64) {
        let nodes = self.nodes;
        let mut next = nodes[node].children.clone();
        while let Some(at) = next.pop() {
            let frame = &mut self.frames[at];
            frame.x *= x;
            frame.y *= y;
            frame.width *= x;
            frame.height *= y;
            next.extend_from_slice(&nodes[at].children);
        }
    }

    /// Whether the node stands for a transition: a gap or a connector between
    /// the shapes of nodes.
    pub fn is_transition(&self, node: usize) -> bool {
        matches!(
            self.data.points[self.nodes[node].point].kind,
            PointKind::ParentTransition | PointKind::SiblingTransition
        )
    }

    /// Applies what the user changed of a shape, after it has its place:
    /// `neighbour` is the size of the shape before it.
    pub fn customise(&mut self, node: usize, neighbour: (f64, f64)) {
        let custom = self.nodes[node].custom;
        let frame = &mut self.frames[node];
        let (middle_x, middle_y) = frame.middle();
        let (wide, high) = (frame.width, frame.height);
        frame.width = wide * custom.scale.0;
        frame.height = high * custom.scale.1;
        frame.x = middle_x - frame.width / 2.0
            + custom.shift.0 * wide
            + custom.neighbour_shift.0 * neighbour.0;
        frame.y = middle_y - frame.height / 2.0
            + custom.shift.1 * high
            + custom.neighbour_shift.1 * neighbour.1;
        frame.rotation += custom.angle;
        if wide > 0.0 && high > 0.0 {
            self.scale(node, custom.scale.0, custom.scale.1);
        }
    }

    /// Each node's box in the diagram's space, in the nodes' order.
    pub fn placed(&self) -> Vec<Frame> {
        let mut out = self.frames.clone();
        // A node stands after its parent.
        for at in 1..out.len() {
            if let Some(parent) = self.nodes[at].parent {
                let (x, y) = (out[parent].x, out[parent].y);
                out[at].x += x;
                out[at].y += y;
            }
        }
        out
    }
}
