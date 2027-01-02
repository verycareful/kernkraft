// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! The timing tree as the file holds it (ECMA-376 Part 1, 19.5), with what
//! playing it needs taken out of each node.

use std::collections::HashMap;

use kernkraft_drawing::LinearRgba;
use kernkraft_opc::{NodeId, XmlDoc};
use unicode_segmentation::UnicodeSegmentation;

use super::{Target, TargetPart};
use crate::xml;

/// Times are written in milliseconds, fractions in thousandths of a percent
/// (ST_PositiveFixedPercentage) and angles in 60000ths of a degree.
const PERCENT: f64 = 100_000.0;
const ANGLE: f64 = 60_000.0;

/// The copies letter and word effects may make on one slide: ten of the
/// longest effect.
const MOST_COPIES: usize = 40_000;

/// The most letters or words animated in turn; longer text moves as one. A
/// copy of the effect is held for each, and this is more than a slide can
/// show.
const MOST_UNITS: usize = 4000;

pub type ColourOf<'a> = dyn Fn(&XmlDoc, NodeId) -> Option<LinearRgba> + 'a;

#[derive(Debug, Default)]
pub struct Tree {
    /// The main sequence, one node for each click.
    pub main: Vec<Node>,
    /// Whether the first node of `main` starts with the slide.
    pub starts_alone: bool,
    pub triggered: Vec<Triggered>,
}

#[derive(Debug)]
pub struct Triggered {
    pub shape: u32,
    pub steps: Vec<Node>,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub id: Option<u32>,
    /// When the node begins in its parent's time, and the length of one pass
    /// through it: worked out once, when the tree is read.
    pub begin: f64,
    pub length: f64,
    pub delay: f64,
    /// Another node this one waits for, and whether for its end.
    pub after: Option<(u32, bool)>,
    /// The simple duration, `None` where the content decides it or nothing
    /// runs.
    pub duration: Option<f64>,
    pub repeat: f64,
    pub repeat_duration: Option<f64>,
    pub auto_reverse: bool,
    pub accelerate: f64,
    pub decelerate: f64,
    pub speed: f64,
    pub remove: bool,
    /// The time filter: pairs of time and remapped time, both 0 to 1.
    pub filter: Vec<(f64, f64)>,
    pub body: Body,
}

#[derive(Debug, Clone)]
pub enum Body {
    Group(Vec<Node>),
    Act(Target, Action),
    /// A node kept in the file and not played here.
    Idle,
}

#[derive(Debug, Clone)]
pub enum Value {
    Number(f64),
    /// A formula or a word, such as `#ppt_x+0.1` or `visible`.
    Text(String),
    Colour(LinearRgba),
}

#[derive(Debug, Clone)]
pub struct Point {
    pub time: f64,
    pub value: Value,
    pub formula: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Action {
    Set {
        attribute: String,
        value: Value,
    },
    Animate {
        attribute: String,
        discrete: bool,
        sum: bool,
        points: Vec<Point>,
        from: Option<String>,
        to: Option<String>,
        by: Option<String>,
    },
    Effect {
        out: bool,
        filter: String,
        subtype: String,
        opacity: Option<f64>,
    },
    Motion {
        path: String,
    },
    Rotate {
        from: Option<f64>,
        to: Option<f64>,
        by: Option<f64>,
    },
    Scale {
        from: Option<(f64, f64)>,
        to: Option<(f64, f64)>,
        by: Option<(f64, f64)>,
    },
    Colour {
        attribute: String,
        from: Option<LinearRgba>,
        to: Option<LinearRgba>,
        shift: [f64; 3],
    },
}

impl Node {
    /// A node that only holds others, starting `delay` into its parent.
    fn group(delay: f64, children: Vec<Node>) -> Node {
        Node {
            id: None,
            begin: 0.0,
            length: 0.0,
            delay,
            after: None,
            duration: None,
            repeat: 1.0,
            repeat_duration: None,
            auto_reverse: false,
            accelerate: 0.0,
            decelerate: 0.0,
            speed: 1.0,
            remove: false,
            filter: Vec::new(),
            body: Body::Group(children),
        }
    }
}

/// The node's time in use, in its own time.
pub fn active(node: &Node) -> f64 {
    node.repeat_duration.unwrap_or_else(|| {
        let cycle = cycle(node);
        if cycle == 0.0 {
            0.0
        } else {
            cycle * node.repeat
        }
    })
}

/// How long one repeat takes, there and back where it reverses.
pub fn cycle(node: &Node) -> f64 {
    node.length * if node.auto_reverse { 2.0 } else { 1.0 }
}

/// How long the node lasts for its parent.
pub fn span(node: &Node) -> f64 {
    if node.speed > 0.0 {
        active(node) / node.speed
    } else {
        active(node)
    }
}

/// Works out when each node begins and how long it lasts, the leaves first
/// and every node once, so that no nesting makes it costly.
fn settle(node: &mut Node) {
    let mut end = 0.0_f64;
    if let Body::Group(children) = &mut node.body {
        let mut known = HashMap::new();
        for child in children {
            settle(child);
            let waited = child
                .after
                .and_then(|(id, at_end)| {
                    known
                        .get(&id)
                        .map(|&(begin, end)| if at_end { end } else { begin })
                })
                .unwrap_or(0.0);
            child.begin = child.delay + waited;
            let last = child.begin + span(child);
            if let Some(id) = child.id {
                known.insert(id, (child.begin, last));
            }
            end = end.max(last);
        }
    }
    node.length = node.duration.unwrap_or(end);
}

/// The longest behaviour in a node.
fn longest(node: &Node) -> Option<f64> {
    match &node.body {
        Body::Group(children) => children.iter().filter_map(longest).reduce(f64::max),
        _ => node.duration.map(|d| node.delay + d),
    }
}

fn target_of(node: &Node) -> Option<Target> {
    match &node.body {
        Body::Group(children) => children.iter().find_map(target_of),
        Body::Act(target, _) => Some(*target),
        Body::Idle => None,
    }
}

fn retarget(node: &mut Node, part: TargetPart) {
    match &mut node.body {
        Body::Group(children) => children.iter_mut().for_each(|c| retarget(c, part)),
        Body::Act(target, _) => target.part = part,
        Body::Idle => {}
    }
}

/// The shape with the drawing id `id`, however deep in groups.
fn shape_with(doc: &XmlDoc, node: NodeId, id: u32) -> Option<NodeId> {
    let own = xml::path(doc, node, &["nvSpPr", "cNvPr"]);
    if own.and_then(|c| xml::number(doc, c, "id")) == Some(id) {
        return Some(node);
    }
    doc.children(node).find_map(|c| shape_with(doc, c, id))
}

/// The first and last character of each letter or word an effect takes in
/// turn. Characters are counted through the shape's whole text, with one for
/// each line break and each paragraph's end; spaces take no turn.
fn text_units(doc: &XmlDoc, target: Target, letters: bool) -> Vec<(u32, u32)> {
    let Some(body) = shape_with(doc, doc.root(), target.shape)
        .and_then(|shape| xml::child(doc, shape, "txBody"))
    else {
        return Vec::new();
    };
    let mut units = Vec::new();
    let mut at = 0;
    let paragraphs = doc
        .children(body)
        .filter(|&c| xml::local(doc, c) == "p" && xml::is_drawing(doc, c));
    for (number, paragraph) in (0..).zip(paragraphs) {
        let wanted = match target.part {
            TargetPart::Paragraphs(first, last) => (first..=last).contains(&number),
            _ => true,
        };
        let mut word: Option<(u32, u32)> = None;
        for run in doc.children(paragraph) {
            let text = match xml::local(doc, run) {
                "r" | "fld" => xml::a_child(doc, run, "t").map(|t| doc.text(t)),
                "br" => Some("\n".to_owned()),
                _ => None,
            };
            for letter in text.unwrap_or_default().graphemes(true) {
                let length = letter.chars().count() as u32;
                let span = (at, at + length - 1);
                at += length;
                if letter.chars().all(char::is_whitespace) {
                    units.extend(word.take().filter(|_| wanted));
                } else if letters {
                    units.extend(wanted.then_some(span));
                } else {
                    word = Some((word.map_or(span.0, |w| w.0), span.1));
                }
            }
        }
        units.extend(word.take().filter(|_| wanted));
        at += 1;
    }
    units
}

struct Reader<'a> {
    doc: &'a XmlDoc,
    colour: &'a ColourOf<'a>,
    report: &'a mut dyn FnMut(String),
    /// Copies made for letters and words on this slide so far.
    copies: usize,
}

/// Reads a slide's `p:timing`; a slide without one has an empty tree.
pub fn read<'a>(
    doc: &'a XmlDoc,
    colour: &'a ColourOf<'a>,
    report: &'a mut dyn FnMut(String),
) -> Tree {
    let mut reader = Reader {
        doc,
        colour,
        report,
        copies: 0,
    };
    let mut tree = Tree::default();
    let root = reader
        .named(doc.root(), "timing")
        .and_then(|t| xml::path(doc, t, &["tnLst", "par", "cTn", "childTnLst"]));
    let Some(root) = root else { return tree };
    for sequence in reader.elements(root) {
        if xml::local(doc, sequence) == "seq" {
            reader.sequence(sequence, &mut tree);
        }
    }
    tree.main
        .iter_mut()
        .chain(tree.triggered.iter_mut().flat_map(|s| &mut s.steps))
        .for_each(settle);
    tree
}

impl Reader<'_> {
    /// The elements inside `node`, taking the newer choice of any
    /// `mc:AlternateContent` among them.
    fn elements(&self, node: NodeId) -> Vec<NodeId> {
        let mut found = Vec::new();
        for child in self.doc.children(node) {
            if xml::local(self.doc, child) == "AlternateContent" {
                if let Some(choice) = self.doc.children(child).next() {
                    found.extend(self.elements(choice));
                }
            } else {
                found.push(child);
            }
        }
        found
    }

    fn named(&self, node: NodeId, name: &str) -> Option<NodeId> {
        self.elements(node)
            .into_iter()
            .find(|&c| xml::local(self.doc, c) == name)
    }

    fn sequence(&mut self, sequence: NodeId, tree: &mut Tree) {
        let Some(common) = self.named(sequence, "cTn") else {
            return;
        };
        let interactive = xml::attr(self.doc, common, "nodeType") == Some("interactiveSeq");
        let groups: Vec<NodeId> = self
            .named(common, "childTnLst")
            .map(|list| self.elements(list))
            .unwrap_or_default();
        let steps: Vec<Node> = groups.iter().map(|&g| self.node(g)).collect();
        if !interactive {
            tree.starts_alone = groups.first().is_some_and(|&g| self.starts_alone(g));
            tree.main = steps;
            return;
        }
        let shape = self
            .named(common, "stCondLst")
            .and_then(|l| xml::path(self.doc, l, &["cond", "tgtEl", "spTgt"]))
            .and_then(|t| xml::number(self.doc, t, "spid"));
        match shape {
            Some(shape) => tree.triggered.push(Triggered { shape, steps }),
            None => (self.report)("a sequence with no shape to start it is not played".to_owned()),
        }
    }

    fn conditions(&self, common: NodeId) -> Vec<NodeId> {
        self.named(common, "stCondLst")
            .map(|l| self.elements(l))
            .unwrap_or_default()
    }

    /// A group starts with the slide where it does not wait for a click.
    fn starts_alone(&self, group: NodeId) -> bool {
        let Some(common) = self.named(group, "cTn") else {
            return false;
        };
        let conditions = self.conditions(common);
        conditions
            .iter()
            .any(|&c| xml::attr(self.doc, c, "evt") == Some("onBegin"))
            || !conditions
                .iter()
                .any(|&c| xml::attr(self.doc, c, "delay") == Some("indefinite"))
    }

    /// The `cTn` of a node: its own for a container, its behaviour's for the
    /// rest.
    fn common(&self, node: NodeId) -> Option<NodeId> {
        self.named(node, "cTn").or_else(|| {
            let behaviour = self
                .named(node, "cBhvr")
                .or_else(|| self.named(node, "cMediaNode"))?;
            self.named(behaviour, "cTn")
        })
    }

    fn time(&self, node: NodeId, name: &str) -> Option<f64> {
        match xml::attr(self.doc, node, name)? {
            "indefinite" => Some(f64::INFINITY),
            text => text.parse().ok(),
        }
    }

    fn fraction(&self, node: NodeId, name: &str) -> Option<f64> {
        xml::number::<f64>(self.doc, node, name).map(|v| v / PERCENT)
    }

    fn node(&mut self, element: NodeId) -> Node {
        let mut node = Node::group(0.0, Vec::new());
        node.body = Body::Idle;
        if let Some(common) = self.common(element) {
            self.timing(common, &mut node);
        }
        node.body = match xml::local(self.doc, element) {
            "par" | "seq" | "excl" => {
                let children = self
                    .named(element, "cTn")
                    .and_then(|c| self.named(c, "childTnLst"))
                    .map(|list| self.elements(list))
                    .unwrap_or_default();
                let children = children.into_iter().map(|c| self.node(c)).collect();
                Body::Group(match self.common(element) {
                    Some(common) => self.iterated(common, children),
                    None => children,
                })
            }
            "audio" | "video" | "cmd" => Body::Idle,
            kind => match self.act(element, kind) {
                Some((target, action)) => Body::Act(target, action),
                None => {
                    (self.report)(format!("an animation step `{kind}` is kept and not played"));
                    Body::Idle
                }
            },
        };
        node
    }

    /// An effect applied letter by letter or word by word (`p:iterate`) as
    /// one copy of it for each, every copy starting a step after the last.
    fn iterated(&mut self, common: NodeId, children: Vec<Node>) -> Vec<Node> {
        let Some(iterate) = self.named(common, "iterate") else {
            return children;
        };
        let letters = match xml::attr(self.doc, iterate, "type") {
            Some("lt") => true,
            Some("wd") => false,
            _ => return children,
        };
        let step = self.elements(iterate).into_iter().next().map(|interval| {
            let value = xml::number::<f64>(self.doc, interval, "val").unwrap_or(0.0);
            // A share of the effect's length, or milliseconds.
            match xml::local(self.doc, interval) {
                "tmPct" => {
                    let length = children.iter().filter_map(longest).fold(0.0, f64::max);
                    value / PERCENT * length
                }
                _ => value,
            }
        });
        // An effect inside one already taken in turns is left as it is, so
        // that no nesting multiplies the copies.
        let target = children.iter().find_map(target_of);
        let Some(target) = target.filter(|t| !matches!(t.part, TargetPart::Characters(..))) else {
            return children;
        };
        let mut units = text_units(self.doc, target, letters);
        if xml::flag(self.doc, iterate, "backwards") == Some(true) {
            units.reverse();
        }
        if units.is_empty() || units.len() > MOST_UNITS {
            return children;
        }
        // Every effect of a long text multiplies, so the slide has a budget.
        let copies = units.len().saturating_mul(children.len());
        if self.copies.saturating_add(copies) > MOST_COPIES {
            (self.report)("letter by letter animation beyond what is played in turn".to_owned());
            return children;
        }
        self.copies += copies;
        let step = step.unwrap_or(0.0).max(0.0);
        units
            .into_iter()
            .enumerate()
            .map(|(i, (first, last))| {
                let mut copies = children.clone();
                let part = TargetPart::Characters(first, last);
                copies.iter_mut().for_each(|c| retarget(c, part));
                Node::group(step * i as f64, copies)
            })
            .collect()
    }

    fn timing(&self, common: NodeId, node: &mut Node) {
        node.id = xml::number(self.doc, common, "id");
        // An indefinite duration holds what was done until the slide is left:
        // there is nothing to run, so the show does not wait for it.
        node.duration = self.time(common, "dur").filter(|d| d.is_finite());
        // `repeatCount` is in thousandths of a repeat.
        node.repeat = self.time(common, "repeatCount").map_or(1.0, |v| v / 1000.0);
        node.repeat_duration = self.time(common, "repeatDur");
        node.auto_reverse = xml::flag(self.doc, common, "autoRev") == Some(true);
        node.accelerate = self.fraction(common, "accel").unwrap_or(0.0);
        node.decelerate = self.fraction(common, "decel").unwrap_or(0.0);
        node.speed = self.fraction(common, "spd").unwrap_or(1.0).abs();
        node.remove = xml::attr(self.doc, common, "fill") == Some("remove");
        node.filter = xml::attr(self.doc, common, "tmFilter")
            .map(time_filter)
            .unwrap_or_default();
        let conditions = self.conditions(common);
        let chosen = conditions
            .iter()
            .find(|&&c| xml::attr(self.doc, c, "evt").is_some())
            .or_else(|| conditions.first());
        if let Some(&condition) = chosen {
            node.delay = self
                .time(condition, "delay")
                .filter(|d| d.is_finite())
                .unwrap_or(0.0);
            let other = self
                .named(condition, "tn")
                .and_then(|t| xml::number(self.doc, t, "val"));
            let at_end = xml::attr(self.doc, condition, "evt") == Some("onEnd");
            node.after = other.map(|id| (id, at_end));
        }
    }

    fn target(&self, behaviour: NodeId) -> Option<Target> {
        let shape = xml::path(self.doc, behaviour, &["tgtEl", "spTgt"])?;
        let id = xml::number(self.doc, shape, "spid")?;
        let range = |node: NodeId| {
            Some((
                xml::number(self.doc, node, "st")?,
                xml::number(self.doc, node, "end")?,
            ))
        };
        let mut part = TargetPart::Shape;
        for inside in self.elements(shape) {
            match xml::local(self.doc, inside) {
                "bg" => part = TargetPart::Background,
                "txEl" => {
                    for text in self.elements(inside) {
                        let Some((first, last)) = range(text) else {
                            continue;
                        };
                        part = match xml::local(self.doc, text) {
                            "pRg" => TargetPart::Paragraphs(first, last),
                            _ => TargetPart::Characters(first, last),
                        };
                    }
                }
                _ => return None,
            }
        }
        Some(Target { shape: id, part })
    }

    fn value(&self, holder: NodeId) -> Option<Value> {
        let node = self.elements(holder).into_iter().next()?;
        let text = || xml::attr(self.doc, node, "val");
        match xml::local(self.doc, node) {
            "strVal" => Some(Value::Text(text()?.to_owned())),
            "boolVal" => Some(Value::Text(text()?.to_owned())),
            "intVal" | "fltVal" => text()?.parse().ok().map(Value::Number),
            "clrVal" => (self.colour)(self.doc, node).map(Value::Colour),
            _ => None,
        }
    }

    fn pair(&self, node: NodeId, name: &str) -> Option<(f64, f64)> {
        let point = self.named(node, name)?;
        Some((
            self.fraction(point, "x").unwrap_or(1.0),
            self.fraction(point, "y").unwrap_or(1.0),
        ))
    }

    fn act(&mut self, element: NodeId, kind: &str) -> Option<(Target, Action)> {
        let behaviour = self.named(element, "cBhvr")?;
        let target = self.target(behaviour)?;
        let attribute = self
            .named(behaviour, "attrNameLst")
            .and_then(|l| self.named(l, "attrName"))
            .map(|n| self.doc.text(n))
            .unwrap_or_default();
        let owned = |name: &str| xml::attr(self.doc, element, name).map(str::to_owned);
        let angle = |name: &str| xml::number::<f64>(self.doc, element, name).map(|v| v / ANGLE);
        let action = match kind {
            "set" => Action::Set {
                value: self.value(self.named(element, "to")?)?,
                attribute,
            },
            "anim" => Action::Animate {
                attribute,
                discrete: xml::attr(self.doc, element, "calcmode") == Some("discrete"),
                sum: xml::attr(self.doc, behaviour, "additive") == Some("sum"),
                points: self.points(element),
                from: owned("from"),
                to: owned("to"),
                by: owned("by"),
            },
            "animEffect" => {
                let filter = xml::attr(self.doc, element, "filter")?;
                let (name, subtype) = match filter.split_once('(') {
                    Some((name, rest)) => (name, rest.trim_end_matches(')')),
                    None => (filter, ""),
                };
                Action::Effect {
                    out: xml::attr(self.doc, element, "transition") == Some("out"),
                    filter: name.to_owned(),
                    subtype: subtype.to_owned(),
                    opacity: xml::attr(self.doc, element, "prLst")
                        .and_then(|p| p.strip_prefix("opacity:"))
                        .and_then(|v| v.trim().trim_end_matches(';').parse().ok()),
                }
            }
            "animMotion" => Action::Motion {
                path: owned("path")?,
            },
            "animRot" => Action::Rotate {
                from: angle("from"),
                to: angle("to"),
                by: angle("by"),
            },
            "animScale" => Action::Scale {
                from: self.pair(element, "from"),
                to: self.pair(element, "to"),
                by: self.pair(element, "by"),
            },
            "animClr" => {
                let colour = |name| (self.colour)(self.doc, self.named(element, name)?);
                let mut shift = [0.0; 3];
                if let Some(by) = self.named(element, "by") {
                    if let Some(hsl) = self.named(by, "hsl") {
                        let part = |name| xml::number::<f64>(self.doc, hsl, name).unwrap_or(0.0);
                        shift = [part("h") / ANGLE, part("s") / PERCENT, part("l") / PERCENT];
                    }
                }
                Action::Colour {
                    attribute,
                    from: colour("from"),
                    to: colour("to"),
                    shift,
                }
            }
            _ => return None,
        };
        Some((target, action))
    }

    fn points(&self, element: NodeId) -> Vec<Point> {
        let Some(list) = self.named(element, "tavLst") else {
            return Vec::new();
        };
        self.elements(list)
            .into_iter()
            .filter_map(|tav| {
                Some(Point {
                    // A point with no time of its own is at the start.
                    time: self.fraction(tav, "tm").unwrap_or(0.0),
                    value: self.value(self.named(tav, "val")?)?,
                    formula: xml::attr(self.doc, tav, "fmla")
                        .filter(|f| !f.is_empty())
                        .map(str::to_owned),
                })
            })
            .collect()
    }
}

/// `"0,0; .5,1; 1,1"` as pairs.
fn time_filter(text: &str) -> Vec<(f64, f64)> {
    text.split(';')
        .filter_map(|pair| {
            let (at, to) = pair.split_once(',')?;
            Some((at.trim().parse().ok()?, to.trim().parse().ok()?))
        })
        .collect()
}
