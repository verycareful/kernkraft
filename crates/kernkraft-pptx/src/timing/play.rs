// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! Playing the tree: each node maps the time since it began onto its own
//! time (repeats, reversing, easing), and its children are played at that.

use std::collections::{BTreeMap, HashMap};

use super::formula::{self, Values};
use super::tree::{Action, Body, Node, Point, Value};
use super::{path, Clip, Frame, LayerFrame, State, Target, Timeline, Tint};

/// A target with no layer on the slide is taken to fill its middle.
const NO_PLACE: [f64; 4] = [0.5, 0.5, 0.0, 0.0];

/// Where a child begins in its parent's time.
fn begin(node: &Node, siblings: &HashMap<u32, (f64, f64)>) -> f64 {
    let waited = node
        .after
        .and_then(|(id, at_end)| {
            siblings
                .get(&id)
                .map(|&(begin, end)| if at_end { end } else { begin })
        })
        .unwrap_or(0.0);
    node.delay + waited
}

/// Each child of a group with the time it begins at.
fn schedule(children: &[Node]) -> Vec<(f64, &Node)> {
    let mut known = HashMap::new();
    children
        .iter()
        .map(|child| {
            let at = begin(child, &known);
            if let Some(id) = child.id {
                known.insert(id, (at, at + span(child)));
            }
            (at, child)
        })
        .collect()
}

/// The length of one pass through a node, before repeats.
fn simple(node: &Node) -> f64 {
    node.duration.unwrap_or_else(|| match &node.body {
        Body::Group(children) => schedule(children)
            .into_iter()
            .map(|(at, child)| at + span(child))
            .fold(0.0, f64::max),
        _ => 0.0,
    })
}

/// How long one repeat takes, there and back where it reverses.
fn cycle(node: &Node) -> f64 {
    simple(node) * if node.auto_reverse { 2.0 } else { 1.0 }
}

/// The node's time in use, in its own time.
fn active(node: &Node) -> f64 {
    node.repeat_duration.unwrap_or_else(|| {
        let cycle = cycle(node);
        if cycle == 0.0 {
            0.0
        } else {
            cycle * node.repeat
        }
    })
}

/// How long the node lasts for its parent.
pub fn span(node: &Node) -> f64 {
    if node.speed > 0.0 {
        active(node) / node.speed
    } else {
        active(node)
    }
}

/// Speeding up over the first `up` of the time and slowing over the last
/// `down`, at a steady speed between.
fn ease(t: f64, up: f64, down: f64) -> f64 {
    if up <= 0.0 && down <= 0.0 || up + down > 1.0 {
        return t;
    }
    let top = 1.0 / (1.0 - up / 2.0 - down / 2.0);
    if t < up {
        top * t * t / (2.0 * up)
    } else if t > 1.0 - down {
        1.0 - top * (1.0 - t) * (1.0 - t) / (2.0 * down)
    } else {
        top * (t - up / 2.0)
    }
}

/// The value of a piecewise linear function through `points` at `t`.
fn through(points: &[(f64, f64)], t: f64) -> f64 {
    let after = points.iter().position(|p| p.0 >= t);
    match after {
        None => points.last().map_or(t, |p| p.1),
        Some(0) => points[0].1,
        Some(i) => {
            let (a, b) = (points[i - 1], points[i]);
            if b.0 > a.0 {
                a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0)
            } else {
                b.1
            }
        }
    }
}

struct Player<'a> {
    timeline: &'a Timeline,
    layers: BTreeMap<Target, LayerFrame>,
}

impl Player<'_> {
    fn place(&self, shape: u32) -> [f64; 4] {
        self.timeline
            .geometry
            .get(&shape)
            .copied()
            .unwrap_or(NO_PLACE)
    }

    fn layer(&mut self, target: Target) -> &mut LayerFrame {
        let [x, y, width, height] = self.place(target.shape);
        self.layers.entry(target).or_insert_with(|| LayerFrame {
            target,
            visible: true,
            opacity: 1.0,
            centre: (x, y),
            size: (width, height),
            rotation: 0.0,
            clip: None,
            tints: Vec::new(),
            styles: BTreeMap::new(),
        })
    }

    /// Lists every target, hiding those whose first change of visibility
    /// shows them: they are on their way in.
    fn prepare<'n>(&mut self, node: &'n Node, seen: &mut BTreeMap<Target, Option<&'n str>>) {
        match &node.body {
            Body::Group(children) => {
                for child in children {
                    self.prepare(child, seen);
                }
            }
            Body::Act(target, action) => {
                self.layer(*target);
                let first = seen.entry(*target).or_default();
                if let Action::Set {
                    attribute,
                    value: Value::Text(value),
                } = action
                {
                    if attribute == "style.visibility" && first.is_none() {
                        *first = Some(value);
                        self.layer(*target).visible = value != "visible";
                    }
                }
            }
            Body::Idle => {}
        }
    }

    /// Plays `node`, `time` milliseconds after it began in its parent.
    fn play(&mut self, node: &Node, time: f64) {
        if time < 0.0 {
            return;
        }
        let local = if node.speed > 0.0 {
            time * node.speed
        } else {
            time
        };
        let length = active(node);
        let done = local >= length;
        if done && node.remove {
            return;
        }
        let (simple, cycle) = (simple(node), cycle(node));
        let mut into = if !cycle.is_finite() {
            local.min(length)
        } else if cycle > 0.0 {
            let now = local.min(length);
            let into = now % cycle;
            // The end of the last pass, not the start of another.
            if into == 0.0 && now > 0.0 && done {
                cycle
            } else {
                into
            }
        } else {
            0.0
        };
        if into > simple {
            into = cycle - into;
        }
        let mut fraction = if !simple.is_finite() {
            0.0
        } else if simple > 0.0 {
            into / simple
        } else {
            1.0
        };
        fraction = ease(fraction, node.accelerate, node.decelerate);
        if !node.filter.is_empty() {
            fraction = through(&node.filter, fraction);
        }
        match &node.body {
            Body::Group(children) => {
                let now = if simple.is_finite() && simple > 0.0 {
                    fraction * simple
                } else {
                    into
                };
                for (at, child) in schedule(children) {
                    self.play(child, now - at);
                }
            }
            Body::Act(target, action) => self.act(*target, action, fraction),
            Body::Idle => {}
        }
    }

    fn act(&mut self, target: Target, action: &Action, f: f64) {
        let place = self.place(target.shape);
        let slide = self.timeline.slide;
        let layer = self.layer(target);
        match action {
            Action::Set { attribute, value } => set(layer, place, attribute, value),
            Action::Animate {
                attribute,
                discrete,
                sum,
                points,
                from,
                to,
                by,
            } => {
                if points.is_empty() {
                    let number = |text: &Option<String>| {
                        let values = Values { place, value: f };
                        text.as_deref().and_then(|t| formula::evaluate(t, values))
                    };
                    let Some(current) = read(layer, attribute) else {
                        return;
                    };
                    let start = number(from).unwrap_or(current);
                    let value = match (number(to), number(by)) {
                        (Some(to), _) => start + (to - start) * f,
                        (None, Some(by)) => start + by * f,
                        (None, None) => return,
                    };
                    write(layer, attribute, value);
                } else {
                    animate(layer, place, attribute, *discrete, *sum, points, f);
                }
            }
            Action::Effect {
                out,
                filter,
                subtype,
                opacity,
            } => {
                let shown = if *out { 1.0 - f } else { f };
                match (filter.as_str(), opacity) {
                    ("image", Some(opacity)) => layer.opacity = *opacity,
                    ("image", None) => {}
                    ("fade", _) => layer.opacity *= shown,
                    _ => {
                        layer.clip = (shown < 1.0).then(|| Clip {
                            filter: filter.clone(),
                            subtype: subtype.clone(),
                            progress: f,
                            out: *out,
                        });
                    }
                }
            }
            Action::Motion { path } => {
                let (x, y) = path::point(path, f, slide);
                layer.centre = (place[0] + x, place[1] + y);
            }
            Action::Rotate { from, to, by } => {
                let start = from.unwrap_or(0.0);
                let end = to.unwrap_or(start + by.unwrap_or(0.0));
                layer.rotation += start + (end - start) * f;
            }
            Action::Scale { from, to, by } => {
                let start = from.unwrap_or((1.0, 1.0));
                let end = to
                    .or(by.map(|by| (start.0 * by.0, start.1 * by.1)))
                    .unwrap_or(start);
                layer.size.0 *= start.0 + (end.0 - start.0) * f;
                layer.size.1 *= start.1 + (end.1 - start.1) * f;
            }
            Action::Colour {
                attribute,
                from,
                to,
                shift,
            } => layer.tints.push(Tint {
                attribute: attribute.clone(),
                from: *from,
                to: *to,
                shift: *shift,
                progress: f,
            }),
        }
    }
}

fn read(layer: &LayerFrame, attribute: &str) -> Option<f64> {
    match attribute {
        "ppt_x" => Some(layer.centre.0),
        "ppt_y" => Some(layer.centre.1),
        "ppt_w" => Some(layer.size.0),
        "ppt_h" => Some(layer.size.1),
        "r" | "style.rotation" => Some(layer.rotation),
        "style.opacity" => Some(layer.opacity),
        _ => None,
    }
}

fn write(layer: &mut LayerFrame, attribute: &str, value: f64) {
    match attribute {
        "ppt_x" => layer.centre.0 = value,
        "ppt_y" => layer.centre.1 = value,
        "ppt_w" => layer.size.0 = value,
        "ppt_h" => layer.size.1 = value,
        "r" | "style.rotation" => layer.rotation = value,
        "style.opacity" => layer.opacity = value,
        _ => {}
    }
}

fn set(layer: &mut LayerFrame, place: [f64; 4], attribute: &str, value: &Value) {
    let text = match value {
        Value::Text(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Colour(colour) => {
            layer.tints.push(Tint {
                attribute: attribute.to_owned(),
                from: None,
                to: Some(*colour),
                shift: [0.0; 3],
                progress: 1.0,
            });
            return;
        }
    };
    if attribute == "style.visibility" {
        layer.visible = text == "visible";
    } else if read(layer, attribute).is_some() {
        if let Some(number) = formula::evaluate(&text, Values { place, value: 1.0 }) {
            write(layer, attribute, number);
        }
    } else {
        layer.styles.insert(attribute.to_owned(), text);
    }
}

/// An animation through values at given times.
fn animate(
    layer: &mut LayerFrame,
    place: [f64; 4],
    attribute: &str,
    discrete: bool,
    sum: bool,
    points: &[Point],
    f: f64,
) {
    let last = points.iter().rposition(|p| p.time <= f).unwrap_or(0);
    let from = &points[last];
    let next = points.get(last + 1).filter(|_| !discrete);
    let along = next.map_or(0.0, |n| {
        if n.time > from.time {
            ((f - from.time) / (n.time - from.time)).clamp(0.0, 1.0)
        } else {
            1.0
        }
    });
    let number = |value: &Value| match value {
        Value::Number(n) => Some(*n),
        Value::Text(text) => formula::evaluate(text, Values { place, value: f }),
        Value::Colour(_) => None,
    };
    let Some(start) = number(&from.value) else {
        // A word or a colour: there is nothing between two of them.
        set(layer, place, attribute, &from.value);
        return;
    };
    let end = next.and_then(|n| number(&n.value)).unwrap_or(start);
    let mut value = start + (end - start) * along;
    if let Some(shaped) = from
        .formula
        .as_deref()
        .and_then(|text| formula::evaluate(text, Values { place, value }))
    {
        value = shaped;
    }
    if sum {
        value += read(layer, attribute).unwrap_or(0.0);
    }
    write(layer, attribute, value);
}

pub fn frame(timeline: &Timeline, state: &State, ms: f64) -> Frame {
    let mut player = Player {
        timeline,
        layers: BTreeMap::new(),
    };
    let tree = &timeline.tree;
    let mut seen = BTreeMap::new();
    let all = tree
        .main
        .iter()
        .chain(tree.triggered.iter().flat_map(|s| &s.steps));
    for node in all {
        player.prepare(node, &mut seen);
    }
    for step in 0..=state.step.min(tree.main.len()) {
        if let Some(group) = timeline.group(step) {
            let time = if step == state.step { ms } else { f64::MAX };
            player.play(group, time);
        }
    }
    for fired in &state.fired {
        let Some(sequence) = tree.triggered.get(fired.sequence) else {
            continue;
        };
        let steps = &sequence.steps;
        for (i, group) in steps.iter().enumerate().take(fired.clicks) {
            let time = if i + 1 == fired.clicks {
                fired.ms
            } else {
                f64::MAX
            };
            player.play(group, time);
        }
    }
    Frame {
        layers: player.layers.into_values().collect(),
    }
}
