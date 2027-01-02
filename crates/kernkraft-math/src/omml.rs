// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading OMML (ECMA-376 Part 1, 22.1) into the model. Inside a DrawingML
//! paragraph the equation stands in an `a14:m` element ([MS-ODRAWXML]
//! 2.2.5), and its run properties are DrawingML's `a:rPr`.

use std::collections::{HashMap, HashSet};

use kernkraft_opc::{NodeId, XmlDoc};

use crate::model::{
    AccentNode, BorderBoxNode, DelimiterNode, Equation, FractionKind, Justification, MathPara,
    MathRun, NaryNode, Node, PhantomNode, Position, RunStyle, Script, Weight,
};

/// The namespace of OMML in transitional and strict documents.
pub const MATH_NAMESPACES: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/math",
    "http://purl.oclc.org/ooxml/officeDocument/math",
];

/// The namespace of the `a14:m` element ([MS-ODRAWXML] 2.2.5).
pub(crate) const DRAWING_2010: &str = "http://schemas.microsoft.com/office/drawing/2010/main";

/// The namespaces of `a:rPr`.
const DRAWING: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];

/// How deeply elements may nest: far past any written equation, and short of
/// what would exhaust a thread's stack while reading or laying out.
const DEPTH: usize = 64;

/// The accent an `acc` with no `chr` takes (22.1.2.1).
const DEFAULT_ACCENT: char = '\u{302}';
/// The operator a `nary` with no `chr` takes (22.1.2.70).
const DEFAULT_OPERATOR: char = '\u{222b}';
/// The character a `groupChr` with no `chr` takes (22.1.2.41).
const DEFAULT_GROUP: char = '\u{23df}';

/// Whether `node` is an equation in a paragraph: `a14:m`.
pub fn is_math(doc: &XmlDoc, node: NodeId) -> bool {
    let name = doc.name(node);
    name.local == "m" && name.namespace == Some(DRAWING_2010)
}

/// The equations of `node`, an `a14:m`, `m:oMathPara` or `m:oMath` element.
pub fn read(doc: &XmlDoc, node: NodeId) -> MathPara {
    let mut reader = Reader {
        doc,
        para: MathPara::default(),
        kept: HashMap::new(),
        reported: HashSet::new(),
    };
    reader.root(node);
    reader.para
}

/// What the one element `node` of an equation says, where it is a structure
/// or a run.
pub(crate) fn read_one(doc: &XmlDoc, node: NodeId) -> Option<Node> {
    let mut reader = Reader {
        doc,
        para: MathPara::default(),
        kept: HashMap::new(),
        reported: HashSet::new(),
    };
    // Arguments and properties are not elements of their own.
    let name = doc.name(node).local;
    let element = matches!(
        name,
        "r" | "f"
            | "sSub"
            | "sSup"
            | "sSubSup"
            | "sPre"
            | "rad"
            | "nary"
            | "d"
            | "func"
            | "acc"
            | "bar"
            | "limLow"
            | "limUpp"
            | "groupChr"
            | "borderBox"
            | "box"
            | "phant"
            | "m"
            | "eqArr"
    );
    element.then(|| reader.element(node, 0)).flatten()
}

struct Reader<'a> {
    doc: &'a XmlDoc,
    para: MathPara,
    /// Where each element of `para.properties` stands, and the problems
    /// already in `para`: a long equation must not search its lists each time.
    kept: HashMap<Option<NodeId>, usize>,
    reported: HashSet<String>,
}

pub(crate) fn is_math_element(doc: &XmlDoc, node: NodeId) -> bool {
    doc.name(node)
        .namespace
        .is_some_and(|n| MATH_NAMESPACES.contains(&n))
}

impl Reader<'_> {
    fn root(&mut self, node: NodeId) {
        match self.doc.name(node).local {
            "oMathPara" => {
                self.para.display = true;
                if let Some(jc) = self
                    .child(node, "oMathParaPr")
                    .and_then(|p| self.val(p, "jc"))
                {
                    self.para.justification = match jc {
                        "left" => Justification::Left,
                        "right" => Justification::Right,
                        "center" => Justification::Center,
                        _ => Justification::CenterGroup,
                    };
                }
                for equation in self.children(node, "oMath") {
                    let nodes = self.list(equation, 0);
                    self.para.equations.push(Equation { nodes });
                }
            }
            "oMath" => {
                let nodes = self.list(node, 0);
                self.para.equations.push(Equation { nodes });
            }
            _ => {
                for child in self.doc.children(node) {
                    if is_math_element(self.doc, child) {
                        self.root(child);
                    }
                }
            }
        }
    }

    fn children(&self, node: NodeId, local: &str) -> Vec<NodeId> {
        self.doc
            .children(node)
            .filter(|&c| is_math_element(self.doc, c) && self.doc.name(c).local == local)
            .collect()
    }

    fn child(&self, node: NodeId, local: &str) -> Option<NodeId> {
        self.doc
            .children(node)
            .find(|&c| is_math_element(self.doc, c) && self.doc.name(c).local == local)
    }

    /// The `val` attribute of `node`, in either of the namespaces.
    fn attribute(&self, node: NodeId) -> Option<&str> {
        MATH_NAMESPACES
            .iter()
            .find_map(|ns| self.doc.attr(node, Some(ns), "val"))
            .or_else(|| self.doc.attr(node, None, "val"))
    }

    /// The value of the property `local` of `properties`.
    fn val<'a>(&'a self, properties: NodeId, local: &str) -> Option<&'a str> {
        let element = self.child(properties, local)?;
        self.attribute(element)
    }

    /// An on/off property (22.9.2.7): absent is `otherwise`, present with no
    /// value is on.
    fn flag(&self, properties: Option<NodeId>, local: &str, otherwise: bool) -> bool {
        let Some(element) = properties.and_then(|p| self.child(p, local)) else {
            return otherwise;
        };
        !matches!(self.attribute(element), Some("off" | "0" | "false"))
    }

    /// A character property: absent is `otherwise`, an empty value is none.
    fn character(
        &self,
        properties: Option<NodeId>,
        local: &str,
        otherwise: Option<char>,
    ) -> Option<char> {
        let Some(element) = properties.and_then(|p| self.child(p, local)) else {
            return otherwise;
        };
        self.attribute(element).and_then(|v| v.chars().next())
    }

    fn keep(&mut self, properties: Option<NodeId>) -> usize {
        *self.kept.entry(properties).or_insert_with(|| {
            self.para.properties.push(properties);
            self.para.properties.len() - 1
        })
    }

    fn run_properties(&self, node: NodeId) -> Option<NodeId> {
        self.doc.children(node).find(|&c| {
            let name = self.doc.name(c);
            name.local == "rPr" && name.namespace.is_some_and(|n| DRAWING.contains(&n))
        })
    }

    /// The run properties of a structure's own characters (`ctrlPr`).
    fn control(&mut self, properties: Option<NodeId>) -> usize {
        let found = properties
            .and_then(|p| self.child(p, "ctrlPr"))
            .and_then(|c| self.run_properties(c));
        self.keep(found)
    }

    /// The argument `local` of `node` (22.1.2.32).
    fn argument(&mut self, node: NodeId, local: &str, depth: usize) -> Vec<Node> {
        match self.child(node, local) {
            Some(element) => {
                let nodes = self.list(element, depth);
                let steps = self
                    .child(element, "argPr")
                    .and_then(|p| self.val(p, "argSz"))
                    .and_then(|v| v.parse::<i8>().ok())
                    .map_or(0, |v| v.clamp(-2, 2));
                if steps == 0 {
                    nodes
                } else {
                    vec![Node::Resized { steps, body: nodes }]
                }
            }
            None => Vec::new(),
        }
    }

    /// The math elements inside `node`, in order.
    fn list(&mut self, node: NodeId, depth: usize) -> Vec<Node> {
        if depth >= DEPTH {
            self.report(format!("equation: nested more than {DEPTH} deep"));
            return Vec::new();
        }
        let mut out = Vec::new();
        for child in self.doc.children(node).collect::<Vec<_>>() {
            if !is_math_element(self.doc, child) {
                continue;
            }
            if let Some(read) = self.element(child, depth + 1) {
                out.push(read);
            }
        }
        out
    }

    fn report(&mut self, problem: String) {
        if self.reported.insert(problem.clone()) {
            self.para.problems.push(problem);
        }
    }

    fn element(&mut self, node: NodeId, depth: usize) -> Option<Node> {
        let local = self.doc.name(node).local.to_owned();
        let properties = self.child(node, &format!("{local}Pr"));
        Some(match local.as_str() {
            "r" => Node::Run(self.run(node)),
            "f" => {
                let kind = match properties.and_then(|p| self.val(p, "type")) {
                    Some("skw") => FractionKind::Skewed,
                    Some("lin") => FractionKind::Linear,
                    Some("noBar") => FractionKind::Stack,
                    _ => FractionKind::Bar,
                };
                Node::Fraction {
                    kind,
                    numerator: self.argument(node, "num", depth),
                    denominator: self.argument(node, "den", depth),
                    properties: self.control(properties),
                }
            }
            "sSub" | "sSup" | "sSubSup" | "sPre" => Node::Scripts {
                base: self.argument(node, "e", depth),
                lower: self
                    .child(node, "sub")
                    .map(|_| self.argument(node, "sub", depth)),
                upper: self
                    .child(node, "sup")
                    .map(|_| self.argument(node, "sup", depth)),
                before: local == "sPre",
                aligned: self.flag(properties, "alnScr", false),
            },
            "rad" => {
                let hidden = self.flag(properties, "degHide", false);
                let degree = self.argument(node, "deg", depth);
                Node::Radical {
                    degree: (!hidden && !degree.is_empty()).then_some(degree),
                    body: self.argument(node, "e", depth),
                    properties: self.control(properties),
                }
            }
            "nary" => {
                let operator = self
                    .character(properties, "chr", Some(DEFAULT_OPERATOR))
                    .unwrap_or(DEFAULT_OPERATOR);
                // With no `limLoc`, Office places the limits of integrals
                // beside them and those of other operators above and below
                // (22.1.2.48 and 22.1.2.71).
                let under_over = match properties.and_then(|p| self.val(p, "limLoc")) {
                    Some("undOvr") => true,
                    Some("subSup") => false,
                    _ => !crate::chars::is_integral(operator),
                };
                let lower = (!self.flag(properties, "subHide", false))
                    .then(|| self.argument(node, "sub", depth));
                let upper = (!self.flag(properties, "supHide", false))
                    .then(|| self.argument(node, "sup", depth));
                Node::Nary(NaryNode {
                    operator,
                    under_over,
                    grow: self.flag(properties, "grow", false),
                    lower: lower.filter(|l| !l.is_empty()),
                    upper: upper.filter(|u| !u.is_empty()),
                    body: self.argument(node, "e", depth),
                    properties: self.control(properties),
                })
            }
            "d" => {
                let parts = self.children(node, "e");
                let parts = parts.into_iter().map(|e| self.list(e, depth)).collect();
                Node::Delimiter(DelimiterNode {
                    open: self.character(properties, "begChr", Some('(')),
                    close: self.character(properties, "endChr", Some(')')),
                    separator: self.character(properties, "sepChr", Some('|')),
                    grow: self.flag(properties, "grow", true),
                    match_content: properties.and_then(|p| self.val(p, "shp")) == Some("match"),
                    parts,
                    properties: self.control(properties),
                })
            }
            "func" => Node::Function {
                name: self.argument(node, "fName", depth),
                argument: self.argument(node, "e", depth),
            },
            "acc" => Node::Accent(AccentNode {
                accent: self
                    .character(properties, "chr", Some(DEFAULT_ACCENT))
                    .unwrap_or(DEFAULT_ACCENT),
                body: self.argument(node, "e", depth),
                properties: self.control(properties),
            }),
            "bar" => Node::Bar {
                position: match properties.and_then(|p| self.val(p, "pos")) {
                    Some("top") => Position::Top,
                    _ => Position::Bottom,
                },
                body: self.argument(node, "e", depth),
                properties: self.control(properties),
            },
            "limLow" | "limUpp" => Node::Limit {
                position: if local == "limLow" {
                    Position::Bottom
                } else {
                    Position::Top
                },
                base: self.argument(node, "e", depth),
                limit: self.argument(node, "lim", depth),
            },
            "groupChr" => Node::GroupCharacter {
                character: self
                    .character(properties, "chr", Some(DEFAULT_GROUP))
                    .unwrap_or(DEFAULT_GROUP),
                position: match properties.and_then(|p| self.val(p, "pos")) {
                    Some("top") => Position::Top,
                    _ => Position::Bottom,
                },
                body: self.argument(node, "e", depth),
                properties: self.control(properties),
            },
            "borderBox" => Node::BorderBox(BorderBoxNode {
                top: !self.flag(properties, "hideTop", false),
                bottom: !self.flag(properties, "hideBot", false),
                left: !self.flag(properties, "hideLeft", false),
                right: !self.flag(properties, "hideRight", false),
                strike_horizontal: self.flag(properties, "strikeH", false),
                strike_vertical: self.flag(properties, "strikeV", false),
                strike_up: self.flag(properties, "strikeBLTR", false),
                strike_down: self.flag(properties, "strikeTLBR", false),
                body: self.argument(node, "e", depth),
                properties: self.control(properties),
            }),
            "box" => Node::Boxed {
                operator: self.flag(properties, "opEmu", false),
                body: self.argument(node, "e", depth),
            },
            "phant" => Node::Phantom(PhantomNode {
                show: self.flag(properties, "show", true),
                zero_width: self.flag(properties, "zeroWid", false),
                zero_ascent: self.flag(properties, "zeroAsc", false),
                zero_descent: self.flag(properties, "zeroDesc", false),
                body: self.argument(node, "e", depth),
            }),
            "m" => self.matrix(node, properties, depth),
            "eqArr" => {
                let rows = self.children(node, "e");
                let rows = rows.into_iter().map(|e| self.list(e, depth)).collect();
                Node::EquationArray {
                    rows,
                    properties: self.control(properties),
                }
            }
            // Properties of the element that holds the list.
            "ctrlPr" | "argPr" => return None,
            other if other.ends_with("Pr") => return None,
            other => {
                self.report(format!("equation: {other} is not drawn"));
                return None;
            }
        })
    }

    fn matrix(&mut self, node: NodeId, properties: Option<NodeId>, depth: usize) -> Node {
        let mut columns = Vec::new();
        if let Some(list) = properties.and_then(|p| self.child(p, "mcs")) {
            for column in self.children(list, "mc") {
                let Some(own) = self.child(column, "mcPr") else {
                    continue;
                };
                let align = match self.val(own, "mcJc") {
                    Some("left") => -1,
                    Some("right") => 1,
                    _ => 0,
                };
                // A matrix has at most 64 columns (22.1.2.23).
                let count = self
                    .val(own, "count")
                    .and_then(|v| v.parse::<u8>().ok())
                    .map_or(1, |c| c.clamp(1, 64));
                columns.extend(std::iter::repeat_n(align, usize::from(count)));
            }
        }
        let rows = self.children(node, "mr");
        let rows = rows
            .into_iter()
            .map(|row| {
                let cells = self.children(row, "e");
                cells.into_iter().map(|e| self.list(e, depth)).collect()
            })
            .collect();
        Node::Matrix {
            rows,
            columns,
            properties: self.control(properties),
        }
    }

    fn run(&mut self, node: NodeId) -> MathRun {
        let own = self.child(node, "rPr");
        let script = match own.and_then(|p| self.val(p, "scr")) {
            Some("script") => Script::Script,
            Some("fraktur") => Script::Fraktur,
            Some("double-struck") => Script::DoubleStruck,
            Some("sans-serif") => Script::SansSerif,
            Some("monospace") => Script::Monospace,
            _ => Script::Roman,
        };
        let weight = match own.and_then(|p| self.val(p, "sty")) {
            Some("p") => Some(Weight::Plain),
            Some("b") => Some(Weight::Bold),
            Some("i") => Some(Weight::Italic),
            Some("bi") => Some(Weight::BoldItalic),
            _ => None,
        };
        let style = RunStyle {
            script,
            weight,
            normal: self.flag(own, "nor", false),
            literal: self.flag(own, "lit", false),
        };
        let break_before = own.is_some_and(|p| self.child(p, "brk").is_some());
        let text = self
            .children(node, "t")
            .into_iter()
            .map(|t| self.doc.text(t))
            .collect();
        let properties = self.run_properties(node);
        MathRun {
            text,
            style,
            break_before,
            properties: self.keep(properties),
        }
    }
}
