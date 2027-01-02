// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A layout definition (ECMA-376 Part 1, 21.4.2): layout nodes, the loops and
//! choices that make them from the data, and their algorithms, shapes,
//! constraints and rules.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use kernkraft_opc::{NodeId, XmlDoc};

use crate::xml;
use crate::DiagramError;

/// Nesting deeper than any real layout's, at which reading stops.
const MOST_DEPTH: usize = 64;

/// A step along the data tree (21.4.7.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Axis {
    Itself,
    Child,
    Descendant,
    DescendantOrSelf,
    Parent,
    Ancestor,
    AncestorOrSelf,
    FollowingSibling,
    PrecedingSibling,
    Following,
    Preceding,
    Root,
    Nothing,
}

/// The kind of point a step keeps (21.4.7.27).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    All,
    Document,
    Node,
    Assistant,
    NotAssistant,
    Normal,
    NotNormal,
    ParentTransition,
    SiblingTransition,
    Presentation,
}

/// The points a `forEach`, `presOf` or `if` names.
#[derive(Debug, Clone, Default)]
pub(crate) struct Select {
    pub axis: Vec<Axis>,
    pub kind: Vec<Kind>,
    pub start: Vec<i64>,
    pub count: Vec<u32>,
    pub step: Vec<i64>,
    pub hide_last: Vec<bool>,
}

#[derive(Debug, Clone)]
pub(crate) struct Condition {
    pub function: String,
    pub argument: String,
    pub operator: String,
    pub value: String,
    pub select: Select,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Algorithm {
    /// `composite`, `conn`, `cycle`, `hierChild`, `hierRoot`, `lin`, `pyra`,
    /// `snake`, `sp` or `tx`; empty where the node names none.
    pub kind: String,
    pub parameters: BTreeMap<String, String>,
}

impl Algorithm {
    pub fn parameter(&self, name: &str) -> Option<&str> {
        self.parameters.get(name).map(String::as_str)
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.parameter(name)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Shape {
    /// A preset shape's name, `conn`, or `None` for no shape.
    pub preset: Option<String>,
    pub rotation: f64,
    pub z_offset: i64,
    pub hide_geometry: bool,
    /// Adjustments by 1-based place in the preset's list.
    pub adjustments: Vec<(usize, f64)>,
}

/// Whose value a constraint sets, or takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Relation {
    #[default]
    Itself,
    Child,
    Descendant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Operator {
    /// The value is set, and says nothing of other nodes.
    #[default]
    Set,
    /// The nodes named take one value between them.
    Equal,
    AtMost,
    AtLeast,
}

/// A constraint (21.4.2.8).
#[derive(Debug, Clone)]
pub(crate) struct Constraint {
    pub kind: String,
    pub relation: Relation,
    pub name: Option<String>,
    pub point: Option<Kind>,
    pub from_kind: Option<String>,
    pub from_relation: Relation,
    pub from_name: Option<String>,
    pub from_point: Option<Kind>,
    pub operator: Operator,
    pub value: Option<f64>,
    pub factor: f64,
}

/// A rule (21.4.2.24): how far a value may give way to make things fit.
#[derive(Debug, Clone)]
pub(crate) struct Rule {
    pub kind: String,
    pub value: Option<f64>,
    /// Whether the value may run on without end (`INF`).
    pub endless: bool,
}

#[derive(Debug)]
pub(crate) struct Node {
    pub name: String,
    pub style_label: Option<String>,
    pub items: Vec<Item>,
}

#[derive(Debug)]
pub(crate) struct ForEach {
    pub select: Select,
    pub items: Vec<Item>,
}

#[derive(Debug)]
pub(crate) enum Item {
    Algorithm(Algorithm),
    Shape(Shape),
    PresentationOf(Select),
    Constraints(Vec<Constraint>),
    Rules(Vec<Rule>),
    Variables(Vec<(String, String)>),
    Node(Arc<Node>),
    ForEach(Arc<ForEach>),
    /// A `forEach` named elsewhere, run here (`ref`).
    Reuse(String),
    /// The branches of a `choose`: the first whose condition holds, the one
    /// with none being the `else`.
    Choose(Vec<(Option<Condition>, Vec<Item>)>),
}

/// A layout definition, ready to be run.
pub struct LayoutDefinition {
    pub(crate) root: Arc<Node>,
    pub(crate) loops: HashMap<String, Arc<ForEach>>,
    /// The definition's `uniqueId`.
    pub id: String,
}

fn axis(word: &str) -> Axis {
    match word {
        "ancst" => Axis::Ancestor,
        "ancstOrSelf" => Axis::AncestorOrSelf,
        "ch" => Axis::Child,
        "des" => Axis::Descendant,
        "desOrSelf" => Axis::DescendantOrSelf,
        "follow" => Axis::Following,
        "followSib" => Axis::FollowingSibling,
        "par" => Axis::Parent,
        "preced" => Axis::Preceding,
        "precedSib" => Axis::PrecedingSibling,
        "root" => Axis::Root,
        "self" => Axis::Itself,
        _ => Axis::Nothing,
    }
}

pub(crate) fn kind(word: &str) -> Kind {
    match word {
        "doc" => Kind::Document,
        "node" => Kind::Node,
        "asst" => Kind::Assistant,
        "nonAsst" => Kind::NotAssistant,
        "norm" => Kind::Normal,
        "nonNorm" => Kind::NotNormal,
        "parTrans" => Kind::ParentTransition,
        "sibTrans" => Kind::SiblingTransition,
        "pres" => Kind::Presentation,
        _ => Kind::All,
    }
}

fn select(doc: &XmlDoc, node: NodeId) -> Select {
    let numbers = |name: &str| -> Vec<i64> {
        xml::list(doc, node, name)
            .iter()
            .filter_map(|w| w.parse().ok())
            .collect()
    };
    Select {
        axis: xml::list(doc, node, "axis")
            .iter()
            .map(|w| axis(w))
            .collect(),
        kind: xml::list(doc, node, "ptType")
            .iter()
            .map(|w| kind(w))
            .collect(),
        start: numbers("st"),
        count: numbers("cnt")
            .into_iter()
            .map(|n| u32::try_from(n).unwrap_or(0))
            .collect(),
        step: numbers("step"),
        hide_last: xml::list(doc, node, "hideLastTrans")
            .iter()
            .map(|w| matches!(w.as_str(), "1" | "true"))
            .collect(),
    }
}

fn relation(word: Option<&str>) -> Relation {
    match word {
        Some("ch") => Relation::Child,
        Some("des") => Relation::Descendant,
        _ => Relation::Itself,
    }
}

fn constraint(doc: &XmlDoc, node: NodeId) -> Constraint {
    let text = |name: &str| {
        xml::attr(doc, node, name)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    Constraint {
        kind: text("type").unwrap_or_default(),
        relation: relation(xml::attr(doc, node, "for")),
        name: text("forName"),
        point: xml::attr(doc, node, "ptType").map(kind),
        from_kind: text("refType").filter(|k| k != "none"),
        from_relation: relation(xml::attr(doc, node, "refFor")),
        from_name: text("refForName"),
        from_point: xml::attr(doc, node, "refPtType").map(kind),
        operator: match xml::attr(doc, node, "op") {
            Some("lte") => Operator::AtMost,
            Some("gte") => Operator::AtLeast,
            Some("equ") => Operator::Equal,
            _ => Operator::Set,
        },
        value: xml::number(doc, node, "val"),
        factor: xml::number(doc, node, "fact").unwrap_or(1.0),
    }
}

fn algorithm(doc: &XmlDoc, node: NodeId) -> Algorithm {
    Algorithm {
        kind: xml::attr(doc, node, "type").unwrap_or_default().to_owned(),
        parameters: xml::children(doc, node, "param")
            .filter_map(|p| {
                Some((
                    xml::attr(doc, p, "type")?.to_owned(),
                    xml::attr(doc, p, "val")?.to_owned(),
                ))
            })
            .collect(),
    }
}

fn shape(doc: &XmlDoc, node: NodeId) -> Shape {
    let adjustments = xml::child(doc, node, "adjLst")
        .into_iter()
        .flat_map(|l| xml::children(doc, l, "adj"))
        .filter_map(|a| {
            let place = xml::attr(doc, a, "idx")?.parse::<usize>().ok()?;
            Some((place, xml::number(doc, a, "val")?))
        })
        .collect();
    Shape {
        preset: xml::attr(doc, node, "type")
            .filter(|t| !matches!(*t, "none" | ""))
            .map(str::to_owned),
        rotation: xml::number(doc, node, "rot").unwrap_or(0.0),
        z_offset: xml::number(doc, node, "zOrderOff").unwrap_or(0.0) as i64,
        hide_geometry: xml::boolean(doc, node, "hideGeom"),
        adjustments,
    }
}

struct Reader<'a> {
    doc: &'a XmlDoc,
    loops: HashMap<String, Arc<ForEach>>,
}

impl Reader<'_> {
    fn items(&mut self, node: NodeId, depth: usize) -> Result<Vec<Item>, DiagramError> {
        if depth > MOST_DEPTH {
            return Err(DiagramError::TooLarge(MOST_DEPTH));
        }
        let doc = self.doc;
        let mut items = Vec::new();
        for child in doc.children(node) {
            let item = match xml::local(doc, child) {
                "alg" => Item::Algorithm(algorithm(doc, child)),
                "shape" => Item::Shape(shape(doc, child)),
                "presOf" => Item::PresentationOf(select(doc, child)),
                "constrLst" => Item::Constraints(
                    xml::children(doc, child, "constr")
                        .map(|c| constraint(doc, c))
                        .collect(),
                ),
                "ruleLst" => Item::Rules(
                    xml::children(doc, child, "rule")
                        .map(|r| Rule {
                            kind: xml::attr(doc, r, "type").unwrap_or_default().to_owned(),
                            value: xml::number(doc, r, "val"),
                            endless: xml::attr(doc, r, "val") == Some("INF"),
                        })
                        .collect(),
                ),
                "varLst" => Item::Variables(
                    doc.children(child)
                        .map(|v| {
                            let value = xml::attr(doc, v, "val").map(str::to_owned);
                            (
                                xml::local(doc, v).to_owned(),
                                value.unwrap_or_else(|| default_of(xml::local(doc, v)).to_owned()),
                            )
                        })
                        .collect(),
                ),
                "layoutNode" => Item::Node(Arc::new(self.node(child, depth + 1)?)),
                "forEach" => match xml::attr(doc, child, "ref").filter(|r| !r.is_empty()) {
                    Some(reference) => Item::Reuse(reference.to_owned()),
                    None => {
                        let each = Arc::new(ForEach {
                            select: select(doc, child),
                            items: self.items(child, depth + 1)?,
                        });
                        if let Some(name) = xml::attr(doc, child, "name") {
                            self.loops.insert(name.to_owned(), each.clone());
                        }
                        Item::ForEach(each)
                    }
                },
                "choose" => {
                    let mut branches = Vec::new();
                    for branch in doc.children(child) {
                        let condition = match xml::local(doc, branch) {
                            "if" => Some(Condition {
                                function: xml::attr(doc, branch, "func")
                                    .unwrap_or_default()
                                    .to_owned(),
                                argument: xml::attr(doc, branch, "arg")
                                    .unwrap_or_default()
                                    .to_owned(),
                                operator: xml::attr(doc, branch, "op")
                                    .unwrap_or_default()
                                    .to_owned(),
                                value: xml::attr(doc, branch, "val").unwrap_or_default().to_owned(),
                                select: select(doc, branch),
                            }),
                            "else" => None,
                            _ => continue,
                        };
                        branches.push((condition, self.items(branch, depth + 1)?));
                    }
                    Item::Choose(branches)
                }
                _ => continue,
            };
            items.push(item);
        }
        Ok(items)
    }

    fn node(&mut self, node: NodeId, depth: usize) -> Result<Node, DiagramError> {
        let text = |name: &str| {
            xml::attr(self.doc, node, name)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        let (name, style_label) = (text("name"), text("styleLbl"));
        Ok(Node {
            name: name.unwrap_or_default(),
            style_label,
            items: self.items(node, depth)?,
        })
    }
}

/// The value of a variable written with none (21.4.6).
pub(crate) fn default_of(variable: &str) -> &'static str {
    match variable {
        "dir" => "norm",
        "hierBranch" => "std",
        "resizeHandles" => "rel",
        "chMax" | "chPref" => "-1",
        "bulletEnabled" | "orgChart" => "0",
        "animLvl" => "none",
        "animOne" => "one",
        _ => "",
    }
}

impl LayoutDefinition {
    /// The name of the outermost layout node, which the whole diagram's
    /// presentation point presents.
    pub fn root_name(&self) -> &str {
        &self.root.name
    }

    /// Reads a `layoutDef` part.
    pub fn read(doc: &XmlDoc) -> Result<LayoutDefinition, DiagramError> {
        let top = doc.root();
        if xml::local(doc, top) != "layoutDef" {
            return Err(DiagramError::NotA("layout definition"));
        }
        let node =
            xml::child(doc, top, "layoutNode").ok_or(DiagramError::NotA("layout definition"))?;
        let mut reader = Reader {
            doc,
            loops: HashMap::new(),
        };
        let root = Arc::new(reader.node(node, 0)?);
        Ok(LayoutDefinition {
            root,
            loops: reader.loops,
            id: xml::attr(doc, top, "uniqueId")
                .unwrap_or_default()
                .to_owned(),
        })
    }
}
