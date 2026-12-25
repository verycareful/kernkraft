// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The data model (ECMA-376 Part 1, 21.4.3): points, the connections between
//! them, and the presentation points that hold what the user changed about a
//! layout's shapes.

use std::collections::{BTreeMap, HashMap};

use kernkraft_opc::{NodeId, XmlDoc};

use crate::xml;
use crate::DiagramError;

/// What a data point is (21.4.7.51).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointKind {
    Document,
    Node,
    Assistant,
    ParentTransition,
    SiblingTransition,
    Presentation,
}

/// The changes a user made to one shape of a layout (21.4.3.4), in the units
/// layout works with: degrees, and fractions of a size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Custom {
    pub angle: f64,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub scale: (f64, f64),
    /// How far the shape is moved, in its own widths and heights.
    pub shift: (f64, f64),
    /// How far the shape is moved, in its neighbours' widths and heights.
    pub neighbour_shift: (f64, f64),
}

impl Default for Custom {
    fn default() -> Custom {
        Custom {
            angle: 0.0,
            flip_horizontal: false,
            flip_vertical: false,
            scale: (1.0, 1.0),
            shift: (0.0, 0.0),
            neighbour_shift: (0.0, 0.0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Point {
    pub id: String,
    pub kind: PointKind,
    /// The presentation point's data point and layout node name.
    pub presents: Option<(String, String)>,
    pub custom: Custom,
    /// Variables set on a presentation point (`presLayoutVars`).
    pub variables: BTreeMap<String, String>,
    /// The point's text body (`t`).
    pub text: Option<NodeId>,
    /// The point's own shape properties (`spPr`), where it holds any.
    pub properties: Option<NodeId>,
}

/// A node under a parent, with the transition points on either side of it.
#[derive(Debug, Clone, Copy)]
pub struct Child {
    pub node: usize,
    pub parent_transition: Option<usize>,
    pub sibling_transition: Option<usize>,
}

/// The points and their places, read from a `dataModel` part.
pub struct DataModel {
    pub doc: XmlDoc,
    pub points: Vec<Point>,
    /// The document point, the root of the tree.
    pub root: usize,
    children: HashMap<usize, Vec<Child>>,
    /// The node a node or a transition belongs under.
    parent: HashMap<usize, usize>,
    /// Presentation points by data point and layout node name.
    presented: HashMap<(usize, String), usize>,
}

/// In 60000ths of a degree (20.1.10.3).
const ANGLE_UNITS: f64 = 60_000.0;
/// Percentages are written in thousandths (22.9.2.9).
const PERCENT_UNITS: f64 = 100_000.0;

fn custom(doc: &XmlDoc, set: NodeId) -> Custom {
    let fraction = |name: &str, otherwise: f64| {
        xml::number(doc, set, name).map_or(otherwise, |v| v / PERCENT_UNITS)
    };
    Custom {
        angle: xml::number(doc, set, "custAng").map_or(0.0, |v| v / ANGLE_UNITS),
        flip_horizontal: xml::boolean(doc, set, "custFlipHor"),
        flip_vertical: xml::boolean(doc, set, "custFlipVert"),
        scale: (fraction("custScaleX", 1.0), fraction("custScaleY", 1.0)),
        shift: (fraction("custLinFactX", 0.0), fraction("custLinFactY", 0.0)),
        neighbour_shift: (
            fraction("custLinFactNeighborX", 0.0),
            fraction("custLinFactNeighborY", 0.0),
        ),
    }
}

impl DataModel {
    pub fn read(doc: XmlDoc) -> Result<DataModel, DiagramError> {
        let top = doc.root();
        if xml::local(&doc, top) != "dataModel" {
            return Err(DiagramError::NotA("data model"));
        }
        let list = xml::child(&doc, top, "ptLst").ok_or(DiagramError::NotA("data model"))?;
        let mut points = Vec::new();
        let mut ids = HashMap::new();
        for node in xml::children(&doc, list, "pt") {
            let id = xml::attr(&doc, node, "modelId")
                .unwrap_or_default()
                .to_owned();
            let kind = match xml::attr(&doc, node, "type") {
                Some("doc") => PointKind::Document,
                Some("asst") => PointKind::Assistant,
                Some("parTrans") => PointKind::ParentTransition,
                Some("sibTrans") => PointKind::SiblingTransition,
                Some("pres") => PointKind::Presentation,
                _ => PointKind::Node,
            };
            let set = xml::child(&doc, node, "prSet");
            let presents = set.and_then(|s| {
                Some((
                    xml::attr(&doc, s, "presAssocID")?.to_owned(),
                    xml::attr(&doc, s, "presName")?.to_owned(),
                ))
            });
            let variables = set
                .and_then(|s| xml::child(&doc, s, "presLayoutVars"))
                .map(|v| {
                    doc.children(v)
                        .filter_map(|c| {
                            Some((
                                xml::local(&doc, c).to_owned(),
                                xml::attr(&doc, c, "val")?.to_owned(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            ids.insert(id.clone(), points.len());
            points.push(Point {
                id,
                kind,
                presents,
                custom: set.map(|s| custom(&doc, s)).unwrap_or_default(),
                variables,
                text: xml::child(&doc, node, "t"),
                properties: xml::child(&doc, node, "spPr")
                    .filter(|&p| doc.children(p).next().is_some()),
            });
        }
        let root = points
            .iter()
            .position(|p| p.kind == PointKind::Document)
            .ok_or(DiagramError::NotA("data model"))?;
        let mut ordered: HashMap<usize, Vec<(u32, Child)>> = HashMap::new();
        let mut parent = HashMap::new();
        let connections = xml::child(&doc, top, "cxnLst");
        for node in connections
            .into_iter()
            .flat_map(|l| xml::children(&doc, l, "cxn"))
        {
            // The other types connect data points to presentation points.
            if !matches!(xml::attr(&doc, node, "type"), None | Some("parOf")) {
                continue;
            }
            let find = |name: &str| -> Result<usize, DiagramError> {
                let id = xml::attr(&doc, node, name).unwrap_or_default();
                ids.get(id)
                    .copied()
                    .ok_or_else(|| DiagramError::NoPoint(id.to_owned()))
            };
            let optional =
                |name: &str| xml::attr(&doc, node, name).and_then(|i| ids.get(i).copied());
            let (source, destination) = (find("srcId")?, find("destId")?);
            let order = xml::number(&doc, node, "srcOrd").unwrap_or(0.0) as u32;
            let child = Child {
                node: destination,
                parent_transition: optional("parTransId"),
                sibling_transition: optional("sibTransId"),
            };
            // A point under two parents, or a loop, is not a tree.
            if destination == root || parent.insert(destination, source).is_some() {
                return Err(DiagramError::NotA("tree of points"));
            }
            for transition in [child.parent_transition, child.sibling_transition]
                .into_iter()
                .flatten()
            {
                parent.insert(transition, source);
            }
            ordered.entry(source).or_default().push((order, child));
        }
        let children = ordered
            .into_iter()
            .map(|(at, mut list)| {
                list.sort_by_key(|&(order, _)| order);
                (at, list.into_iter().map(|(_, c)| c).collect())
            })
            .collect();
        let presented = points
            .iter()
            .enumerate()
            .filter(|(_, p)| p.kind == PointKind::Presentation)
            .filter_map(|(at, p)| {
                let (assoc, name) = p.presents.as_ref()?;
                Some(((*ids.get(assoc)?, name.clone()), at))
            })
            .collect();
        Ok(DataModel {
            doc,
            points,
            root,
            children,
            parent,
            presented,
        })
    }

    pub fn children(&self, point: usize) -> &[Child] {
        self.children.get(&point).map_or(&[], Vec::as_slice)
    }

    pub fn parent(&self, point: usize) -> Option<usize> {
        self.parent.get(&point).copied()
    }

    /// How many parents stand above a node or a transition: 0 for the
    /// document.
    pub fn depth(&self, point: usize) -> usize {
        std::iter::successors(self.parent(point), |&p| self.parent(p))
            // A loop of parents cannot be longer than the points.
            .take(self.points.len())
            .count()
    }

    /// The presentation point that holds the changes to the shape the layout
    /// node `name` makes for `point`.
    pub fn presentation(&self, point: usize, name: &str) -> Option<&Point> {
        self.presented
            .get(&(point, name.to_owned()))
            .map(|&at| &self.points[at])
    }
}
