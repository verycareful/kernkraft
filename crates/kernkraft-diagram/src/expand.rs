// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Running a layout definition over the data: the loops and choices give the
//! tree of layout nodes that are placed and drawn (21.4.2.14, 21.4.2.6).

use std::collections::{BTreeMap, HashSet};

use crate::data::{Custom, DataModel, PointKind};
use crate::layout::{
    default_of, Algorithm, Axis, Condition, Constraint, Item, Kind, LayoutDefinition, Node, Rule,
    Select, Shape,
};
use crate::DiagramError;

/// Far more shapes than any real diagram makes: each is drawn and fitted.
const MOST_NODES: usize = 4_000;
/// Far more turns of the layout's loops than a diagram of that many nodes
/// takes: a loop that calls itself makes no node and can turn without end.
const MOST_TURNS: usize = 200_000;
/// Deeper than any real layout's loops nest.
const MOST_DEPTH: usize = 96;
/// Constraints, rules and variables over all nodes: every turn of a loop adds
/// them again, and this many are some tens of megabytes.
const MOST_ENTRIES: usize = 200_000;

/// One layout node made for one data point.
#[derive(Debug)]
pub(crate) struct PresNode {
    pub name: String,
    pub point: usize,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub algorithm: Algorithm,
    pub shape: Shape,
    /// The points whose text the node shows (`presOf`).
    pub text: Vec<usize>,
    pub constraints: Vec<Constraint>,
    pub rules: Vec<Rule>,
    pub variables: BTreeMap<String, String>,
    pub style_label: Option<String>,
    pub custom: Custom,
    /// The data's presentation point for this node, where it has one.
    pub presentation: Option<usize>,
}

pub(crate) struct Tree {
    /// The first is the root; a node stands after its parent.
    pub nodes: Vec<PresNode>,
}

struct Run<'a> {
    data: &'a DataModel,
    layout: &'a LayoutDefinition,
    nodes: Vec<PresNode>,
    /// How often a list of items has been followed.
    turns: usize,
    /// Constraints, rules and variables held by the nodes so far.
    entries: usize,
}

impl Run<'_> {
    /// The children of `parent` with their transitions, in order.
    fn sequence(&self, parent: usize, hide_last: bool) -> Vec<usize> {
        let children = self.data.children(parent);
        let mut out = Vec::new();
        for (at, child) in children.iter().enumerate() {
            out.extend(child.parent_transition);
            out.push(child.node);
            if !(hide_last && at + 1 == children.len()) {
                out.extend(child.sibling_transition);
            }
        }
        out
    }

    fn below(&self, point: usize, hide_last: bool, out: &mut Vec<usize>, depth: usize) {
        if depth > MOST_DEPTH || out.len() > MOST_NODES {
            return;
        }
        for item in self.sequence(point, hide_last) {
            out.push(item);
            if matches!(
                self.data.points[item].kind,
                PointKind::Node | PointKind::Assistant
            ) {
                self.below(item, hide_last, out, depth + 1);
            }
        }
    }

    fn siblings(&self, point: usize, hide_last: bool) -> (Vec<usize>, Vec<usize>) {
        let Some(parent) = self.data.parent(point) else {
            return (Vec::new(), Vec::new());
        };
        // The last transition is in the sequence while looking for `point`,
        // and leaves it only afterwards.
        let all = self.sequence(parent, false);
        let shown: HashSet<usize> = self.sequence(parent, hide_last).into_iter().collect();
        let Some(at) = all.iter().position(|&p| p == point) else {
            return (Vec::new(), Vec::new());
        };
        let keep = |list: &[usize]| -> Vec<usize> {
            list.iter().copied().filter(|p| shown.contains(p)).collect()
        };
        (keep(&all[..at]), keep(&all[at + 1..]))
    }

    fn along(&self, point: usize, axis: Axis, hide_last: bool) -> Vec<usize> {
        let ancestors = || -> Vec<usize> {
            std::iter::successors(self.data.parent(point), |&p| self.data.parent(p))
                .take(MOST_DEPTH)
                .collect()
        };
        match axis {
            Axis::Itself => vec![point],
            Axis::Child => self.sequence(point, hide_last),
            Axis::Descendant | Axis::DescendantOrSelf => {
                let mut out = Vec::new();
                if axis == Axis::DescendantOrSelf {
                    out.push(point);
                }
                self.below(point, hide_last, &mut out, 0);
                out
            }
            Axis::Parent => self.data.parent(point).into_iter().collect(),
            Axis::Ancestor => ancestors(),
            Axis::AncestorOrSelf => {
                let mut out = vec![point];
                out.extend(ancestors());
                out
            }
            Axis::PrecedingSibling => self.siblings(point, hide_last).0,
            Axis::FollowingSibling => self.siblings(point, hide_last).1,
            Axis::Preceding | Axis::Following => {
                let (before, after) = self.siblings(point, hide_last);
                let chosen = if axis == Axis::Preceding {
                    before
                } else {
                    after
                };
                let mut out = Vec::new();
                for item in chosen {
                    out.push(item);
                    self.below(item, hide_last, &mut out, 0);
                }
                out
            }
            Axis::Root => vec![self.data.root],
            Axis::Nothing => Vec::new(),
        }
    }

    fn is(&self, point: usize, kind: Kind) -> bool {
        let own = self.data.points[point].kind;
        match kind {
            Kind::All => true,
            Kind::Document => own == PointKind::Document,
            Kind::Node | Kind::Normal => matches!(own, PointKind::Node | PointKind::Assistant),
            Kind::Assistant => own == PointKind::Assistant,
            Kind::NotAssistant => own == PointKind::Node,
            Kind::NotNormal | Kind::Presentation => matches!(
                own,
                PointKind::ParentTransition | PointKind::SiblingTransition
            ),
            Kind::ParentTransition => own == PointKind::ParentTransition,
            Kind::SiblingTransition => own == PointKind::SiblingTransition,
        }
    }

    /// The points `select` names from `point` (21.4.7.7: each step of the
    /// axis list runs from what the one before found).
    fn select(&self, point: usize, select: &Select) -> Vec<usize> {
        let mut current = vec![point];
        for (step, &axis) in select.axis.iter().enumerate() {
            let kind = select.kind.get(step).copied().unwrap_or(Kind::All);
            let hide_last = select.hide_last.get(step).copied().unwrap_or(true);
            let start = select.start.get(step).copied().unwrap_or(1);
            let count = select.count.get(step).copied().unwrap_or(0);
            let stride = select.step.get(step).copied().unwrap_or(1);
            let mut next = Vec::new();
            for from in current {
                let found: Vec<usize> = self
                    .along(from, axis, hide_last)
                    .into_iter()
                    .filter(|&p| self.is(p, kind))
                    .collect();
                next.extend(window(&found, start, count, stride));
                if next.len() > MOST_NODES {
                    break;
                }
            }
            current = next;
        }
        if select.axis.is_empty() {
            Vec::new()
        } else {
            current
        }
    }

    /// The value of a variable at `node`: the data's for it or a node above,
    /// or else the layout's (21.4.6).
    fn variable(&self, node: usize, name: &str) -> String {
        let mut at = Some(node);
        while let Some(current) = at {
            let node = &self.nodes[current];
            let own = node
                .presentation
                .and_then(|p| self.data.points[p].variables.get(name));
            if let Some(value) = own.or_else(|| node.variables.get(name)) {
                return value.clone();
            }
            at = node.parent;
        }
        default_of(name).to_owned()
    }

    fn holds(&self, node: usize, point: usize, condition: &Condition) -> bool {
        let found = || self.select(point, &condition.select);
        // Where `point` stands among its parent's points of the kind asked.
        let place = || -> (i64, i64) {
            let kind = condition.select.kind.last().copied().unwrap_or(Kind::All);
            let among: Vec<usize> = self.data.parent(point).map_or_else(
                || vec![point],
                |parent| {
                    self.sequence(parent, false)
                        .into_iter()
                        .filter(|&p| self.is(p, kind))
                        .collect()
                },
            );
            let at = among.iter().position(|&p| p == point).unwrap_or(0);
            (
                i64::try_from(at).unwrap_or(0) + 1,
                i64::try_from(among.len()).unwrap_or(0),
            )
        };
        let number = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let value = match condition.function.as_str() {
            "cnt" => number(found().len()),
            "pos" => place().0,
            "revPos" => {
                let (at, of) = place();
                of - at + 1
            }
            "posEven" => i64::from(place().0 % 2 == 0),
            "posOdd" => i64::from(place().0 % 2 == 1),
            "depth" => number(self.data.depth(point)),
            "maxDepth" => number(
                found()
                    .into_iter()
                    .map(|p| self.data.depth(p))
                    .max()
                    .unwrap_or(0),
            ),
            "var" => {
                let held = self.variable(node, &condition.argument);
                return match (held.parse::<i64>(), condition.value.parse::<i64>()) {
                    (Ok(a), Ok(b)) => compare(a.cmp(&b), &condition.operator),
                    _ => (held == condition.value) == (condition.operator != "neq"),
                };
            }
            _ => return false,
        };
        let Ok(wanted) = condition.value.parse::<i64>() else {
            return false;
        };
        compare(value.cmp(&wanted), &condition.operator)
    }

    fn make(
        &mut self,
        definition: &Node,
        point: usize,
        parent: Option<usize>,
        depth: usize,
    ) -> Result<usize, DiagramError> {
        if self.nodes.len() >= MOST_NODES {
            return Err(DiagramError::TooLarge(MOST_NODES));
        }
        let presentation = self
            .data
            .presentation(point, &definition.name)
            .and_then(|p| self.data.points.iter().position(|q| q.id == p.id));
        let at = self.nodes.len();
        self.nodes.push(PresNode {
            name: definition.name.clone(),
            point,
            parent,
            children: Vec::new(),
            algorithm: Algorithm::default(),
            shape: Shape::default(),
            text: Vec::new(),
            constraints: Vec::new(),
            rules: Vec::new(),
            variables: BTreeMap::new(),
            style_label: definition.style_label.clone(),
            custom: presentation
                .map(|p| self.data.points[p].custom)
                .unwrap_or_default(),
            presentation,
        });
        if let Some(parent) = parent {
            self.nodes[parent].children.push(at);
        }
        self.run(&definition.items, at, point, depth + 1)?;
        Ok(at)
    }

    /// Counts `more` entries against [`MOST_ENTRIES`].
    fn take(&mut self, more: usize) -> Result<(), DiagramError> {
        self.entries = self.entries.saturating_add(more);
        if self.entries > MOST_ENTRIES {
            return Err(DiagramError::TooLarge(MOST_ENTRIES));
        }
        Ok(())
    }

    fn run(
        &mut self,
        items: &[Item],
        node: usize,
        point: usize,
        depth: usize,
    ) -> Result<(), DiagramError> {
        if depth > MOST_DEPTH {
            return Err(DiagramError::TooLarge(MOST_DEPTH));
        }
        self.turns += 1;
        if self.turns > MOST_TURNS {
            return Err(DiagramError::TooLarge(MOST_TURNS));
        }
        for item in items {
            match item {
                Item::Algorithm(a) => self.nodes[node].algorithm = a.clone(),
                Item::Shape(s) => self.nodes[node].shape = s.clone(),
                Item::PresentationOf(select) => {
                    self.nodes[node].text = self.select(point, select);
                }
                Item::Constraints(c) => {
                    self.take(c.len())?;
                    self.nodes[node].constraints.extend(c.iter().cloned());
                }
                Item::Rules(r) => {
                    self.take(r.len())?;
                    self.nodes[node].rules.extend(r.iter().cloned());
                }
                Item::Variables(v) => {
                    self.take(v.len())?;
                    self.nodes[node].variables.extend(v.iter().cloned());
                }
                Item::Node(definition) => {
                    self.make(definition, point, Some(node), depth)?;
                }
                Item::ForEach(each) => {
                    for found in self.select(point, &each.select) {
                        self.run(&each.items, node, found, depth + 1)?;
                    }
                }
                Item::Reuse(name) => {
                    let layout = self.layout;
                    if let Some(each) = layout.loops.get(name) {
                        for found in self.select(point, &each.select) {
                            self.run(&each.items, node, found, depth + 1)?;
                        }
                    }
                }
                Item::Choose(branches) => {
                    let chosen = branches.iter().find(|(condition, _)| {
                        condition
                            .as_ref()
                            .is_none_or(|c| self.holds(node, point, c))
                    });
                    if let Some((_, items)) = chosen {
                        self.run(items, node, point, depth + 1)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Every `stride`th of `found` from the `start`th, counted from 1 or from the
/// end where negative, and no more than `count` where that is not 0.
fn window(found: &[usize], start: i64, count: u32, stride: i64) -> Vec<usize> {
    let length = i64::try_from(found.len()).unwrap_or(i64::MAX);
    let mut at = if start < 0 { length + start } else { start - 1 };
    let mut out = Vec::new();
    while at >= 0 && at < length && stride != 0 {
        if count != 0 && out.len() >= count as usize {
            break;
        }
        if let Ok(index) = usize::try_from(at) {
            out.extend(found.get(index));
        }
        at = at.saturating_add(stride);
    }
    out
}

fn compare(order: std::cmp::Ordering, operator: &str) -> bool {
    match operator {
        "gt" => order.is_gt(),
        "gte" => order.is_ge(),
        "lt" => order.is_lt(),
        "lte" => order.is_le(),
        "neq" => order.is_ne(),
        _ => order.is_eq(),
    }
}

pub(crate) fn expand(data: &DataModel, layout: &LayoutDefinition) -> Result<Tree, DiagramError> {
    let mut run = Run {
        data,
        layout,
        nodes: Vec::new(),
        turns: 0,
        entries: 0,
    };
    run.make(&layout.root, data.root, None, 0)?;
    Ok(Tree { nodes: run.nodes })
}
