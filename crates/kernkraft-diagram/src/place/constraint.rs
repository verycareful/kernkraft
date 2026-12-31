// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Constraints (21.4.2.8), applied in the order written, a node's before its
//! children's. A length written as a plain value is in millimetres and a text
//! size in points.

use super::{composite, Placer};
use crate::expand::PresNode;
use crate::layout::{Constraint, Kind, Operator, Relation};

const POINTS_PER_MILLIMETRE: f64 = 72.0 / 25.4;

fn is_font(kind: &str) -> bool {
    matches!(kind, "primFontSz" | "secFontSz")
}

fn is_margin(kind: &str) -> bool {
    matches!(kind, "lMarg" | "rMarg" | "tMarg" | "bMarg")
}

/// Values that are ratios or counts, not lengths.
fn is_ratio(kind: &str) -> bool {
    matches!(kind, "alignOff" | "pyraAcctRatio" | "stemThick")
}

/// How many references to nodes that were not made are followed in a row.
const MOST_REFERENCES: usize = 8;

fn apply(operator: Operator, present: Option<f64>, value: f64) -> f64 {
    match (operator, present) {
        (Operator::AtMost, Some(p)) => p.min(value),
        (Operator::AtLeast, Some(p)) => p.max(value),
        _ => value,
    }
}

impl Placer<'_> {
    fn matches(&self, node: usize, name: Option<&str>, point: Option<Kind>) -> bool {
        let PresNode {
            name: own,
            point: of,
            ..
        } = &self.nodes[node];
        let kind = self.data.points[*of].kind;
        name.is_none_or(|n| n == own)
            && point.is_none_or(|p| {
                use crate::data::PointKind as P;
                match p {
                    Kind::All => true,
                    Kind::Node | Kind::Normal => matches!(kind, P::Node | P::Assistant),
                    Kind::Assistant => kind == P::Assistant,
                    Kind::NotAssistant => kind == P::Node,
                    Kind::ParentTransition => kind == P::ParentTransition,
                    Kind::SiblingTransition => kind == P::SiblingTransition,
                    Kind::NotNormal | Kind::Presentation => {
                        matches!(kind, P::ParentTransition | P::SiblingTransition)
                    }
                    Kind::Document => kind == P::Document,
                }
            })
    }

    /// The nodes a constraint of `node` names.
    fn named(
        &self,
        node: usize,
        relation: Relation,
        name: Option<&str>,
        point: Option<Kind>,
    ) -> Vec<usize> {
        match relation {
            Relation::Itself => vec![node],
            Relation::Child => self.nodes[node]
                .children
                .iter()
                .copied()
                .filter(|&c| self.matches(c, name, point))
                .collect(),
            Relation::Descendant => {
                let mut out = Vec::new();
                let mut next: Vec<usize> =
                    self.nodes[node].children.iter().rev().copied().collect();
                while let Some(at) = next.pop() {
                    if self.matches(at, name, point) {
                        out.push(at);
                    }
                    next.extend(self.nodes[at].children.iter().rev());
                }
                out
            }
        }
    }

    /// What the constraints of `node` say a named node's `kind` is, for a
    /// reference to a node this diagram has none of: a gap between the only
    /// node and the next still sizes the gaps that are shares of it.
    fn unmade(&self, node: usize, asked: &Constraint, kind: &str, steps: usize) -> Option<f64> {
        let name = asked.from_name.as_deref()?;
        let said = self.nodes[node].constraints.iter().find(|c| {
            c.relation == asked.from_relation && c.name.as_deref() == Some(name) && c.kind == kind
        })?;
        match &said.from_kind {
            Some(from) => self
                .followed(node, said, from, steps.checked_sub(1)?)
                .map(|v| v * said.factor),
            None => said.value.map(|v| v * POINTS_PER_MILLIMETRE),
        }
    }

    /// The value a constraint takes from another node.
    fn taken(&self, node: usize, constraint: &Constraint, kind: &str) -> Option<f64> {
        self.followed(node, constraint, kind, MOST_REFERENCES)
    }

    /// As [`Self::taken`], with `steps` references left to follow.
    fn followed(
        &self,
        node: usize,
        constraint: &Constraint,
        kind: &str,
        steps: usize,
    ) -> Option<f64> {
        let found = self.named(
            node,
            constraint.from_relation,
            constraint.from_name.as_deref(),
            constraint.from_point,
        );
        let Some(&source) = found.first() else {
            return self.unmade(node, constraint, kind, steps);
        };
        let values = &self.values[source];
        if is_font(kind) {
            return values.font;
        }
        // An edge nothing names comes from the middle or the far edge and the
        // size, each moved by what is named after it with `Off`.
        let moved =
            |name: &str| Some(values.get(name)? + values.get(&format!("{name}Off")).unwrap_or(0.0));
        let from_middle = |middle: &str, size: &str, side: f64| {
            Some(values.get(middle)? + side * moved(size)? / 2.0)
        };
        let held = match kind {
            // And a size nothing names from the two edges.
            "w" => values.get("w").or_else(|| Some(moved("r")? - moved("l")?)),
            "h" => values.get("h").or_else(|| Some(moved("b")? - moved("t")?)),
            "l" => values
                .get("l")
                .or_else(|| from_middle("ctrX", "w", -1.0))
                .or_else(|| Some(moved("r")? - moved("w")?)),
            "t" => values
                .get("t")
                .or_else(|| from_middle("ctrY", "h", -1.0))
                .or_else(|| Some(moved("b")? - moved("h")?)),
            "r" => values
                .get("r")
                .or_else(|| from_middle("ctrX", "w", 1.0))
                .or_else(|| Some(values.get("l").unwrap_or(0.0) + values.get("w")?)),
            "b" => values
                .get("b")
                .or_else(|| from_middle("ctrY", "h", 1.0))
                .or_else(|| Some(values.get("t").unwrap_or(0.0) + values.get("h")?)),
            "ctrX" => values
                .get("ctrX")
                .or_else(|| Some(values.get("l").unwrap_or(0.0) + values.get("w")? / 2.0)),
            "ctrY" => values
                .get("ctrY")
                .or_else(|| Some(values.get("t").unwrap_or(0.0) + values.get("h")? / 2.0)),
            _ => values.get(kind),
        };
        held.or_else(|| {
            // A size nothing has set is that of what holds the node.
            matches!(kind, "w" | "h" | "r" | "b")
                .then(|| {
                    let own = &self.values[node];
                    own.get(if matches!(kind, "w" | "r") { "w" } else { "h" })
                })
                .flatten()
        })
        .or(Some(0.0))
    }

    /// The size what holds `node` gives it, where `room` is what a size
    /// nothing sets takes.
    pub(super) fn given(&self, node: usize, room: (f64, f64)) -> (f64, f64) {
        let values = &self.values[node];
        (
            values.get("w").unwrap_or(room.0),
            values.get("h").unwrap_or(room.1),
        )
    }

    /// What the node says of its own width and height (`h refType="w"`), and
    /// a composite's aspect ratio, applied to a size it was given. A plain
    /// length of its own stands only where what holds it names none.
    pub(super) fn own(&self, node: usize, mut size: (f64, f64)) -> (f64, f64) {
        for constraint in &self.nodes[node].constraints {
            if constraint.relation != Relation::Itself
                || constraint.from_relation != Relation::Itself
            {
                continue;
            }
            let value = match (constraint.from_kind.as_deref(), constraint.value) {
                (Some("w"), _) => size.0 * constraint.factor,
                (Some("h"), _) => size.1 * constraint.factor,
                (None, Some(v))
                    if matches!(constraint.operator, Operator::AtMost | Operator::AtLeast)
                        || self.values[node].get(&constraint.kind).is_none() =>
                {
                    v * POINTS_PER_MILLIMETRE
                }
                _ => continue,
            };
            let target = match constraint.kind.as_str() {
                "w" => &mut size.0,
                "h" => &mut size.1,
                _ => continue,
            };
            *target = apply(constraint.operator, Some(*target), value);
        }
        composite::aspect(&self.nodes[node].algorithm, size.0, size.1)
    }

    /// The size of `node` in a room: what it was given, with its own word on
    /// it.
    pub(super) fn wanted(&self, node: usize, room: (f64, f64)) -> (f64, f64) {
        self.own(node, self.given(node, room))
    }

    pub(super) fn constrain(&mut self, node: usize) {
        let nodes = self.nodes;
        for constraint in &nodes[node].constraints {
            let kind = constraint.kind.as_str();
            let targets = self.named(
                node,
                constraint.relation,
                constraint.name.as_deref(),
                constraint.point,
            );
            if is_font(kind) {
                let value = match &constraint.from_kind {
                    Some(from) => self
                        .taken(node, constraint, from)
                        .map(|v| v * constraint.factor),
                    None => constraint.value,
                };
                let group = (constraint.operator == Operator::Equal
                    && constraint.relation != Relation::Itself)
                    .then(|| {
                        self.groups += 1;
                        self.groups
                    });
                // The secondary size is that of the lines below the first.
                if kind != "primFontSz" {
                    continue;
                }
                for target in targets {
                    let values = &mut self.values[target];
                    if let Some(value) = value.filter(|v| *v > 0.0) {
                        values.font = Some(apply(constraint.operator, values.font, value));
                    }
                    if group.is_some() {
                        values.group = group;
                    }
                }
                continue;
            }
            if is_margin(kind) && constraint.from_kind.as_deref().is_some_and(is_font) {
                for target in targets {
                    self.values[target]
                        .margins
                        .insert(kind.to_owned(), constraint.factor);
                }
                continue;
            }
            let value = match (&constraint.from_kind, constraint.value) {
                (Some(from), _) => self
                    .taken(node, constraint, from)
                    .map(|v| v * constraint.factor),
                (None, Some(v)) if is_ratio(kind) => Some(v),
                (None, Some(v)) => Some(v * POINTS_PER_MILLIMETRE),
                // The algorithm works out a connector's length.
                (None, None) if kind == "connDist" => None,
                // Several made equal, with no length named for them.
                (None, None)
                    if constraint.operator == Operator::Equal
                        && constraint.relation != Relation::Itself =>
                {
                    None
                }
                (None, None) => Some(0.0),
            };
            let Some(value) = value.filter(|v| v.is_finite()) else {
                continue;
            };
            let limit = constraint.relation == Relation::Itself
                && matches!(constraint.operator, Operator::AtMost | Operator::AtLeast);
            let follows = !limit
                && constraint.from_relation == constraint.relation
                && constraint.from_name == constraint.name
                && matches!(
                    (kind, constraint.from_kind.as_deref()),
                    ("h", Some("w")) | ("w", Some("h"))
                );
            // A child said to be as tall as it is wide, and too tall for what
            // holds it, is made square at that height.
            let square = follows
                && kind == "h"
                && constraint.operator == Operator::Equal
                && constraint.relation == Relation::Child;
            let room = self.values[node]
                .get("h")
                .filter(|&room| square && value > room);
            for target in targets {
                let values = &mut self.values[target];
                if let Some(room) = room {
                    values.lengths.insert("w".to_owned(), room);
                }
                let value = room.unwrap_or(value);
                let present = values.get(kind);
                values
                    .lengths
                    .insert(kind.to_owned(), apply(constraint.operator, present, value));
                values.width_follows |= follows && kind == "w";
                values.height_follows |= follows && kind == "h";
            }
        }
    }
}
