// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Treemaps and sunbursts: the categories as a tree, each level's largest
//! first.

use std::collections::HashMap;

use kernkraft_drawing::Colour;
use kernkraft_scene::{Path, Rect};

use crate::canvas::{Canvas, Hold, CENTRE};
use crate::chartex::{ChartEx, Series};
use crate::chartex_draw::WHITE;
use crate::format;
use crate::model::TextLook;
use crate::ChartError;

/// The most levels of a hierarchy followed.
const MOST_LEVELS: usize = 32;
const HAIR: f64 = 0.75;
/// The room between a box's edge and its words.
const INSET: f64 = 3.0;
/// The degrees one straight piece of an arc may cover.
const ARC_STEP: f64 = 3.0;

#[derive(Default)]
struct Node {
    name: String,
    value: f64,
    /// The top-level branch this belongs to, counted in the data's order.
    branch: u32,
    /// The point this leaf is.
    point: Option<u32>,
    children: Vec<Node>,
    /// Where each branch stands among `children` while the tree is built.
    named: HashMap<String, usize>,
}

/// The names of a point's branch and what is under it, the top one first.
fn path_of(levels: &[Vec<String>], point: usize) -> Vec<&str> {
    let mut path: Vec<&str> = levels
        .iter()
        .take(MOST_LEVELS)
        .rev()
        .map(|l| l.get(point).map_or("", String::as_str))
        .collect();
    while path.len() > 1 && path.last() == Some(&"") {
        path.pop();
    }
    path
}

fn tree(model: &ChartEx, series: &Series) -> Node {
    let mut root = Node::default();
    let Some(data) = model.data(series.data) else {
        return root;
    };
    for (point, value) in (0u32..).zip(&data.values) {
        let Some(value) = value.filter(|&v| v > 0.0) else {
            continue;
        };
        let path = path_of(&data.levels, point as usize);
        let mut node = &mut root;
        node.value += value;
        for (depth, name) in path.iter().enumerate() {
            let leaf = depth + 1 == path.len();
            let found = (!leaf).then(|| node.named.get(*name).copied()).flatten();
            let at = found.unwrap_or_else(|| {
                let branch = if depth == 0 {
                    // Fewer branches than points.
                    node.children.len() as u32
                } else {
                    node.branch
                };
                if !leaf {
                    node.named.insert((*name).to_owned(), node.children.len());
                }
                node.children.push(Node {
                    name: (*name).to_owned(),
                    branch,
                    point: leaf.then_some(point),
                    ..Node::default()
                });
                node.children.len() - 1
            });
            node = &mut node.children[at];
            node.value += value;
        }
    }
    sort(&mut root);
    root
}

fn sort(node: &mut Node) {
    node.children.sort_by(|a, b| b.value.total_cmp(&a.value));
    node.children.iter_mut().for_each(sort);
}

/// The top-level branches' names, in the data's order.
pub fn branches(model: &ChartEx) -> Vec<String> {
    let Some(series) = model.series.first() else {
        return Vec::new();
    };
    let mut top = tree(model, series).children;
    top.sort_by_key(|n| n.branch);
    top.into_iter().map(|n| n.name).collect()
}

/// The worst ratio of sides in a row of `areas` laid along `side`.
fn worst(areas: &[f64], side: f64) -> f64 {
    let sum: f64 = areas.iter().sum();
    areas
        .iter()
        .map(|&a| {
            let ratio = side * side * a / (sum * sum);
            ratio.max(1.0 / ratio)
        })
        .fold(0.0, f64::max)
}

/// Places for `values`, largest first, filling `room` as near squares as
/// may be (Bruls, Huizing and van Wijk, squarified treemaps).
fn squarify(values: &[f64], mut room: Rect) -> Vec<Rect> {
    let whole: f64 = values.iter().sum();
    let scale = room.width * room.height / whole;
    let areas: Vec<f64> = values.iter().map(|v| v * scale).collect();
    let mut out = Vec::with_capacity(values.len());
    let mut start = 0;
    while start < areas.len() {
        let wide = room.width >= room.height;
        let side = room.width.min(room.height);
        let mut end = start + 1;
        while end < areas.len()
            && worst(&areas[start..=end], side) <= worst(&areas[start..end], side)
        {
            end += 1;
        }
        let row = &areas[start..end];
        let thickness = row.iter().sum::<f64>() / side;
        let mut along = 0.0;
        for &area in row {
            let length = area / thickness;
            out.push(if wide {
                Rect {
                    x: room.x,
                    y: room.y + along,
                    width: thickness,
                    height: length,
                }
            } else {
                Rect {
                    x: room.x + along,
                    y: room.y,
                    width: length,
                    height: thickness,
                }
            });
            along += length;
        }
        if wide {
            room.x += thickness;
            room.width -= thickness;
        } else {
            room.y += thickness;
            room.height -= thickness;
        }
        start = end;
    }
    out
}

fn words_of(model: &ChartEx, series: &Series, node: &Node) -> Option<String> {
    let labels = series.labels.as_ref()?;
    let mut parts = Vec::new();
    if labels.series {
        parts.push(series.name.clone());
    }
    if labels.category {
        parts.push(node.name.clone());
    }
    if labels.value {
        let code = labels
            .number_format
            .as_deref()
            .or_else(|| model.data(series.data).and_then(|d| d.format.as_deref()))
            .unwrap_or("General");
        parts.push(format::number(code, node.value, false).text);
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// The look of words inside a coloured shape.
fn inside_look(model: &ChartEx, series: &Series) -> TextLook {
    let mut look = series
        .labels
        .as_ref()
        .map_or_else(|| model.look.clone(), |l| l.look.over(&model.look));
    look.colour = look.colour.or_else(|| Some(Colour::srgb([255, 255, 255])));
    look
}

fn leaf_format<'a>(series: &'a Series, node: &Node) -> &'a crate::model::Format {
    node.point
        .and_then(|p| series.points.iter().find(|d| d.0 == p))
        .map_or(&series.format, |d| &d.1)
}

fn map_node(
    canvas: &mut Canvas<'_>,
    model: &ChartEx,
    series: &Series,
    node: &Node,
    room: Rect,
) -> Result<(), ChartError> {
    if node.children.is_empty() {
        let colour = canvas.accent(node.branch);
        canvas.block(
            room,
            leaf_format(series, node),
            Some(colour),
            Some((WHITE, HAIR)),
        )?;
        if let Some(words) = words_of(model, series, node) {
            let look = inside_look(model, series);
            let (w, h) = canvas.measure(&words, &look)?;
            if w + 2.0 * INSET <= room.width && h + INSET <= room.height {
                let foot = (room.x + INSET, room.y + room.height - INSET);
                canvas.write(&words, &look, foot, Hold { x: 0.0, y: 1.0 }, 0.0)?;
            }
        }
        return Ok(());
    }
    let values: Vec<f64> = node.children.iter().map(|c| c.value).collect();
    for (child, place) in node.children.iter().zip(squarify(&values, room)) {
        map_node(canvas, model, series, child, place)?;
    }
    Ok(())
}

pub fn treemap(
    canvas: &mut Canvas<'_>,
    model: &ChartEx,
    series: &Series,
    room: Rect,
) -> Result<(), ChartError> {
    let root = tree(model, series);
    if root.children.is_empty() || room.width <= 0.0 || room.height <= 0.0 {
        return Ok(());
    }
    let values: Vec<f64> = root.children.iter().map(|c| c.value).collect();
    let places = squarify(&values, room);
    for (branch, &place) in root.children.iter().zip(&places) {
        map_node(canvas, model, series, branch, place)?;
    }
    // The branches' names lie over their boxes.
    for (branch, place) in root.children.iter().zip(places) {
        if branch.children.is_empty() {
            continue;
        }
        let look = inside_look(model, series);
        let (w, h) = canvas.measure(&branch.name, &look)?;
        if w + 2.0 * INSET <= place.width && h + INSET <= place.height {
            let head = (place.x + INSET, place.y + INSET);
            canvas.write(&branch.name, &look, head, Hold { x: 0.0, y: 0.0 }, 0.0)?;
        }
    }
    Ok(())
}

fn depth_of(node: &Node) -> usize {
    node.children
        .iter()
        .map(|c| 1 + depth_of(c))
        .max()
        .unwrap_or(0)
}

/// The point `radius` from `centre` at `angle` degrees clockwise from the top.
fn on_circle(centre: (f64, f64), radius: f64, angle: f64) -> (f64, f64) {
    let (sin, cos) = angle.to_radians().sin_cos();
    (centre.0 + radius * sin, centre.1 - radius * cos)
}

fn sector(centre: (f64, f64), inner: f64, outer: f64, from: f64, to: f64) -> Path {
    // At most a full turn over `ARC_STEP`.
    let pieces = (((to - from) / ARC_STEP).ceil() as usize).max(1);
    let angle = |i: usize| from + (to - from) * i as f64 / pieces as f64;
    let points: Vec<(f64, f64)> = (0..=pieces)
        .map(|i| on_circle(centre, outer, angle(i)))
        .chain(
            (0..=pieces)
                .rev()
                .map(|i| on_circle(centre, inner, angle(i))),
        )
        .collect();
    Path::polygon(&points)
}

struct Rings {
    centre: (f64, f64),
    /// The width of one ring, and of the hole.
    width: f64,
}

fn ring(
    canvas: &mut Canvas<'_>,
    model: &ChartEx,
    series: &Series,
    node: &Node,
    rings: &Rings,
    depth: usize,
    span: (f64, f64),
) -> Result<(), ChartError> {
    let mut from = span.0;
    for child in &node.children {
        let to = from + (span.1 - span.0) * child.value / node.value;
        let inner = rings.width * (depth as f64 + 1.0);
        let outer = inner + rings.width;
        let path = sector(rings.centre, inner, outer, from, to);
        let colour = canvas.accent(child.branch);
        let format = leaf_format(series, child);
        canvas.fill(&path, format, Some(colour))?;
        canvas.stroke(&path, format, Some((WHITE, HAIR)))?;
        if let Some(words) = words_of(model, series, child) {
            let look = inside_look(model, series);
            let (w, h) = canvas.measure(&words, &look)?;
            let middle = (from + to) / 2.0;
            let radius = (inner + outer) / 2.0;
            // The words run out along the radius, upright where they can be.
            let room = (to - from).to_radians() * radius;
            if h <= room && w <= rings.width {
                let turn = if middle < 180.0 {
                    middle - 90.0
                } else {
                    middle - 270.0
                };
                let at = on_circle(rings.centre, radius, middle);
                canvas.write(&words, &look, at, CENTRE, turn)?;
            }
        }
        ring(canvas, model, series, child, rings, depth + 1, (from, to))?;
        from = to;
    }
    Ok(())
}

pub fn sunburst(
    canvas: &mut Canvas<'_>,
    model: &ChartEx,
    series: &Series,
    room: Rect,
) -> Result<(), ChartError> {
    let root = tree(model, series);
    let depth = depth_of(&root);
    if depth == 0 {
        return Ok(());
    }
    let rings = Rings {
        centre: (room.x + room.width / 2.0, room.y + room.height / 2.0),
        width: room.width.min(room.height).max(0.0) / 2.0 / (depth as f64 + 1.0),
    };
    ring(canvas, model, series, &root, &rings, 0, (0.0, 360.0))
}
