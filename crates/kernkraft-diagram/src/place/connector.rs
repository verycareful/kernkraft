// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `conn`: a line or a block arrow from one node's shape to another's, drawn
//! once every shape has its place.

use super::{Frame, Placer};
use crate::data::PointKind;

/// The share of the distance between two shapes that an arrow leaves clear at
/// each end where the layout sets no padding: PowerPoint's arrows in a cycle
/// are 0.53 of the distance.
const PADDING: f64 = 0.235;

/// A line in its node's box.
#[derive(Debug, Clone)]
pub(crate) struct Line {
    pub points: Vec<(f64, f64)>,
    pub arrow_at_start: bool,
    pub arrow_at_end: bool,
}

/// Which way a connection leaves a shape.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Leaves {
    Sideways,
    UpOrDown,
    Anywhere,
}

/// Where on `frame` the site named `site` is, towards `other`.
fn site(frame: &Frame, name: &str, other: (f64, f64), round: bool) -> ((f64, f64), Leaves) {
    let (left, top) = (frame.x, frame.y);
    let (right, bottom) = (left + frame.width, top + frame.height);
    let (x, y) = frame.middle();
    match name {
        "tCtr" => ((x, top), Leaves::UpOrDown),
        "bCtr" => ((x, bottom), Leaves::UpOrDown),
        "midL" => ((left, y), Leaves::Sideways),
        "midR" => ((right, y), Leaves::Sideways),
        "tL" => ((left, top), Leaves::Anywhere),
        "tR" => ((right, top), Leaves::Anywhere),
        "bL" => ((left, bottom), Leaves::Anywhere),
        "bR" => ((right, bottom), Leaves::Anywhere),
        "ctr" => ((x, y), Leaves::Anywhere),
        _ => (edge(frame, other, round), Leaves::Anywhere),
    }
}

/// Where the line from the middle of `frame` towards `other` leaves it.
fn edge(frame: &Frame, other: (f64, f64), round: bool) -> (f64, f64) {
    let (x, y) = frame.middle();
    let (dx, dy) = (other.0 - x, other.1 - y);
    let (half_wide, half_tall) = (frame.width / 2.0, frame.height / 2.0);
    if (dx == 0.0 && dy == 0.0) || half_wide <= 0.0 || half_tall <= 0.0 {
        return (x, y);
    }
    let reach = if round {
        1.0 / (dx / half_wide).hypot(dy / half_tall)
    } else {
        (half_wide / dx.abs()).min(half_tall / dy.abs())
    };
    (x + dx * reach, y + dy * reach)
}

impl Placer<'_> {
    /// The first of `node` and what is below it that draws a shape.
    fn shaped(&self, node: usize) -> Option<usize> {
        let shape = &self.nodes[node].shape;
        if shape.preset.as_deref().is_some_and(|p| p != "conn") && !shape.hide_geometry {
            return Some(node);
        }
        self.nodes[node]
            .children
            .iter()
            .find_map(|&c| self.shaped(c))
    }

    /// The node made for the data point `point` that is named `name`, or else
    /// its first shape.
    fn of_point(&self, point: usize, name: Option<&str>) -> Option<usize> {
        let made = || (0..self.nodes.len()).filter(|&n| self.nodes[n].point == point);
        name.and_then(|name| made().find(|&n| self.nodes[n].name == name))
            .or_else(|| made().find_map(|n| self.shaped(n)))
    }

    /// The two shapes a connector joins.
    fn ends(&self, connector: usize) -> Option<(usize, usize)> {
        let node = &self.nodes[connector];
        let source = node.algorithm.parameter("srcNode");
        let destination = node.algorithm.parameter("dstNode");
        let point = &self.data.points[node.point];
        if point.kind == PointKind::ParentTransition {
            let parent = self.data.parent(node.point)?;
            let child = self
                .data
                .children(parent)
                .iter()
                .find(|c| c.parent_transition == Some(node.point))?;
            return Some((
                self.of_point(parent, source)?,
                self.of_point(child.node, destination)?,
            ));
        }
        // Between the shapes before and after it, round to the start.
        let siblings = &self.nodes[node.parent?].children;
        let at = siblings.iter().position(|&s| s == connector)?;
        let usable = |&&s: &&usize| {
            s != connector
                && self.nodes[s].algorithm.kind != "conn"
                && self.nodes[s].point != node.point
                && self.shaped(s).is_some()
        };
        let before = siblings[..at]
            .iter()
            .rev()
            .chain(siblings[at..].iter().rev())
            .find(usable)?;
        let after = siblings[at..]
            .iter()
            .chain(siblings[..at].iter())
            .find(usable)?;
        let pick = |sibling: usize, name: Option<&str>| {
            self.of_point(self.nodes[sibling].point, name)
                .filter(|_| name.is_some())
                .or_else(|| self.shaped(sibling))
        };
        Some((pick(*before, source)?, pick(*after, destination)?))
    }

    pub(super) fn connect(&mut self) {
        let nodes = self.nodes;
        for connector in 0..nodes.len() {
            if nodes[connector].algorithm.kind != "conn" {
                continue;
            }
            let Some((from, to)) = self.ends(connector) else {
                self.frames[connector] = Frame::default();
                continue;
            };
            let placed = self.placed();
            let (a, b) = (&placed[from], &placed[to]);
            let algorithm = &nodes[connector].algorithm;
            let round = |n: usize| {
                nodes[n]
                    .shape
                    .preset
                    .as_deref()
                    .is_some_and(|p| matches!(p, "ellipse" | "donut"))
            };
            let pick = |parameter: &str, frame: &Frame, other: &Frame, node: usize| {
                let towards = other.middle();
                let names = algorithm.parameter(parameter).unwrap_or("auto");
                let nearness = |p: (f64, f64)| (p.0 - towards.0).hypot(p.1 - towards.1);
                names
                    .split_ascii_whitespace()
                    .map(|name| site(frame, name, towards, round(node)))
                    .min_by(|a, b| nearness(a.0).total_cmp(&nearness(b.0)))
                    .unwrap_or_else(|| site(frame, "auto", towards, round(node)))
            };
            let (start, leaves) = pick("begPts", a, b, from);
            let (end, arrives) = pick("endPts", b, a, to);
            let origin = nodes[connector]
                .parent
                .map_or((0.0, 0.0), |p| (placed[p].x, placed[p].y));
            let ending = algorithm.parameter("endSty").unwrap_or("arr");
            let beginning = algorithm.parameter("begSty").unwrap_or("noArr");
            let frame = if algorithm.parameter("dim") == Some("1D") {
                let points = route(
                    start,
                    end,
                    (leaves, arrives),
                    algorithm.parameter("connRout").unwrap_or("stra"),
                );
                let low = points.iter().fold((f64::INFINITY, f64::INFINITY), |l, p| {
                    (l.0.min(p.0), l.1.min(p.1))
                });
                let high = points
                    .iter()
                    .fold((f64::NEG_INFINITY, f64::NEG_INFINITY), |h, p| {
                        (h.0.max(p.0), h.1.max(p.1))
                    });
                Frame {
                    x: low.0 - origin.0,
                    y: low.1 - origin.1,
                    width: high.0 - low.0,
                    height: high.1 - low.1,
                    line: Some(Line {
                        points: points.iter().map(|p| (p.0 - low.0, p.1 - low.1)).collect(),
                        arrow_at_start: beginning == "arr",
                        arrow_at_end: ending != "noArr",
                    }),
                    ..Frame::default()
                }
            } else {
                let (dx, dy) = (end.0 - start.0, end.1 - start.1);
                let distance = dx.hypot(dy);
                let values = &self.values[connector];
                let padding = |name: &str| values.get(name).unwrap_or(PADDING * distance);
                let (first, last) = (padding("begPad"), padding("endPad"));
                let length = (distance - first - last).max(0.0);
                // The algorithm that holds the connector has shrunk the
                // thickness its constraints gave with everything else.
                // A plain line is as thick as its stem.
                let stem = values
                    .get("stemThick")
                    .filter(|_| beginning != "arr" && ending == "noArr");
                let thickness = if let Some(stem) = stem {
                    stem
                } else if values.get("h").is_some() {
                    self.frames[connector].height
                } else {
                    a.height.min(b.height) / 4.0
                };
                let along = if distance > 0.0 {
                    (first + length / 2.0) / distance
                } else {
                    0.5
                };
                let middle = (start.0 + dx * along, start.1 + dy * along);
                Frame {
                    x: middle.0 - length / 2.0 - origin.0,
                    y: middle.1 - thickness / 2.0 - origin.1,
                    width: length,
                    height: thickness,
                    rotation: dy.atan2(dx).to_degrees().rem_euclid(360.0),
                    ..Frame::default()
                }
            };
            // Text on a connector stands in the connector's box.
            for &child in &nodes[connector].children {
                self.frames[child] = Frame {
                    x: 0.0,
                    y: 0.0,
                    width: frame.width,
                    height: frame.height,
                    ..Frame::default()
                };
            }
            self.frames[connector] = frame;
        }
    }
}

/// The corners of a line from `start` to `end`.
fn route(
    start: (f64, f64),
    end: (f64, f64),
    ways: (Leaves, Leaves),
    routing: &str,
) -> Vec<(f64, f64)> {
    let mut points = vec![start];
    if routing == "bend" && (start.0 - end.0).abs() > 0.5 && (start.1 - end.1).abs() > 0.5 {
        match ways {
            (Leaves::UpOrDown, Leaves::Sideways) => points.push((start.0, end.1)),
            (Leaves::Sideways, Leaves::UpOrDown) => points.push((end.0, start.1)),
            (Leaves::Sideways, _) => {
                let middle = (start.0 + end.0) / 2.0;
                points.extend([(middle, start.1), (middle, end.1)]);
            }
            _ => {
                let middle = (start.1 + end.1) / 2.0;
                points.extend([(start.0, middle), (end.0, middle)]);
            }
        }
    }
    points.push(end);
    points
}
