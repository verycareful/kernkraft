// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Writing an equation as OMML. Where it takes the place of another, what
//! was not edited is copied from that one as it stood, with its properties.

use kernkraft_opc::{Name, NodeId, OpcError, XmlDoc};

use crate::linear::normalized;
use crate::model::{FractionKind, MathRun, Node, Position};
use crate::omml::{is_math_element, read_one, DRAWING_2010, MATH_NAMESPACES};

const DRAWING: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];
const FONT: &str = "Cambria Math";
/// The properties the typed form of an equation says, so that an old value of
/// one must not outlive an edit.
const TYPED: [&str; 11] = [
    "type", "chr", "pos", "vertJc", "begChr", "sepChr", "endChr", "degHide", "limLoc", "subHide",
    "supHide",
];
/// Property elements in the order the schema has them within any one
/// properties element (ECMA-376-1 22.1).
const PROPERTY_ORDER: [&str; 43] = [
    "type",
    "chr",
    "pos",
    "vertJc",
    "begChr",
    "sepChr",
    "endChr",
    "degHide",
    "limLoc",
    "grow",
    "shp",
    "subHide",
    "supHide",
    "alnScr",
    "baseJc",
    "maxDist",
    "objDist",
    "plcHide",
    "rSpRule",
    "cGpRule",
    "rSp",
    "cSp",
    "cGp",
    "mcs",
    "opEmu",
    "noBreak",
    "diff",
    "brk",
    "aln",
    "show",
    "zeroWid",
    "zeroAsc",
    "zeroDesc",
    "transp",
    "hideTop",
    "hideBot",
    "hideLeft",
    "hideRight",
    "strikeH",
    "strikeV",
    "strikeBLTR",
    "strikeTLBR",
    "ctrlPr",
];

/// An element of the equation being edited, and what it says.
struct Old {
    node: NodeId,
    says: Vec<Node>,
}

struct Writer<'a> {
    doc: &'a mut XmlDoc,
    strict: usize,
    /// Elements of the old equation not yet written again.
    old: Vec<Old>,
    /// The `a:rPr` new text and new structures are given a copy of.
    run: Option<NodeId>,
    control: Option<NodeId>,
}

/// A new `a14:m` element holding `nodes`, not yet anywhere in `doc`. `old` is
/// the `a14:m` it takes the place of; `like` an `a:rPr` whose size and colour
/// new text takes where there is none.
pub fn write(
    doc: &mut XmlDoc,
    nodes: &[Node],
    display: bool,
    strict: bool,
    old: Option<NodeId>,
    like: Option<NodeId>,
) -> Result<NodeId, OpcError> {
    let mut writer = Writer {
        doc,
        strict: usize::from(strict),
        old: Vec::new(),
        run: None,
        control: None,
    };
    if let Some(old) = old {
        writer.learn(old);
    }
    writer.run = writer.run.or(like);
    let holder = writer.doc.create_element(Name {
        namespace: Some(DRAWING_2010),
        prefix: "a14",
        local: "m",
    })?;
    let equation = if display {
        let para = writer.add(holder, "oMathPara")?;
        writer.add(para, "oMath")?
    } else {
        writer.add(holder, "oMath")?
    };
    writer.list(equation, &normalized(nodes))?;
    Ok(holder)
}

impl Writer<'_> {
    fn learn(&mut self, node: NodeId) {
        let children: Vec<NodeId> = self.doc.children(node).collect();
        for child in children {
            let local = self.doc.name(child).local.to_owned();
            if local == "rPr" && !is_math_element(self.doc, child) {
                self.run = self.run.or(Some(child));
                continue;
            }
            if local == "ctrlPr" {
                self.control = self.control.or(Some(child));
                continue;
            }
            if is_math_element(self.doc, child) {
                if let Some(says) = read_one(self.doc, child) {
                    let says = normalized(&[says]);
                    if !says.is_empty() {
                        self.old.push(Old { node: child, says });
                    }
                }
            }
            self.learn(child);
        }
    }

    fn add(&mut self, parent: NodeId, local: &str) -> Result<NodeId, OpcError> {
        let child = self.doc.create_element(Name {
            namespace: Some(MATH_NAMESPACES[self.strict]),
            prefix: "m",
            local,
        })?;
        self.append(parent, child)?;
        Ok(child)
    }

    fn append(&mut self, parent: NodeId, child: NodeId) -> Result<(), OpcError> {
        let at = self.doc.children(parent).count();
        self.doc.insert(parent, at, child)
    }

    fn attribute(&mut self, node: NodeId, local: &str, value: &str) -> Result<(), OpcError> {
        let name = Name {
            namespace: None,
            prefix: "",
            local,
        };
        self.doc.set_attr(node, name, value)
    }

    /// A property element with its `m:val`.
    fn val(&mut self, parent: NodeId, local: &str, value: &str) -> Result<(), OpcError> {
        let child = self.add(parent, local)?;
        let name = Name {
            namespace: Some(MATH_NAMESPACES[self.strict]),
            prefix: "m",
            local: "val",
        };
        self.doc.set_attr(child, name, value)
    }

    fn copied(&mut self, parent: NodeId, node: NodeId) -> Result<(), OpcError> {
        let source = self.doc.clone();
        let copy = self.doc.import(&source, node);
        self.append(parent, copy)
    }

    /// The `a:rPr` of a new run or structure.
    fn run_properties(&mut self, parent: NodeId, italic: bool) -> Result<(), OpcError> {
        let namespace = DRAWING[self.strict];
        let drawing = |local| Name {
            namespace: Some(namespace),
            prefix: "a",
            local,
        };
        let properties = match self.run {
            Some(like) => {
                let source = self.doc.clone();
                let copy = self.doc.import(&source, like);
                self.doc.rename(copy, "rPr")?;
                copy
            }
            None => {
                let new = self.doc.create_element(drawing("rPr"))?;
                self.attribute(new, "lang", "en-US")?;
                new
            }
        };
        self.attribute(properties, "i", if italic { "1" } else { "0" })?;
        let fonts: Vec<NodeId> = self
            .doc
            .children(properties)
            .filter(|&c| matches!(self.doc.name(c).local, "latin" | "hlinkClick"))
            .collect();
        for font in fonts {
            self.doc.remove(font)?;
        }
        let latin = self.doc.create_element(drawing("latin"))?;
        self.attribute(latin, "typeface", FONT)?;
        // `latin` stands after the fill and effects (21.1.2.3.9).
        let at = self
            .doc
            .children(properties)
            .take_while(|&c| {
                !matches!(
                    self.doc.name(c).local,
                    "ea" | "cs" | "sym" | "hlinkMouseOver" | "rtl" | "extLst"
                )
            })
            .count();
        self.doc.insert(properties, at, latin)?;
        self.append(parent, properties)
    }

    /// The properties element of a structure, filled by `fill`, with the
    /// control properties every structure has.
    fn properties(
        &mut self,
        parent: NodeId,
        local: &str,
        fill: &[(&str, &str)],
    ) -> Result<NodeId, OpcError> {
        // The old structure of this kind whose text changed: what the typed
        // form cannot say (hidden sides, column alignment) is taken from it.
        let kind = self.doc.name(parent).local.to_owned();
        let held = self
            .old
            .iter()
            .position(|o| self.doc.name(o.node).local == kind)
            .map(|at| self.old.remove(at).node)
            .and_then(|node| {
                self.doc
                    .children(node)
                    .find(|&c| self.doc.name(c).local == local)
            });
        let mut kept: Vec<NodeId> = held.map_or_else(Vec::new, |old| {
            self.doc
                .children(old)
                .filter(|&c| {
                    let name = self.doc.name(c).local;
                    name != "ctrlPr" && !TYPED.contains(&name) && fill.iter().all(|f| f.0 != name)
                })
                .collect()
        });
        let properties = self.add(parent, local)?;
        // Both go in the order the schema gives a properties element.
        let rank = |name: &str| PROPERTY_ORDER.iter().position(|&p| p == name);
        for &(name, value) in fill {
            while let Some(&first) = kept.first() {
                if rank(self.doc.name(first).local) >= rank(name) {
                    break;
                }
                self.copied(properties, first)?;
                kept.remove(0);
            }
            self.val(properties, name, value)?;
        }
        for node in kept {
            self.copied(properties, node)?;
        }
        match self.control {
            Some(control) => self.copied(properties, control)?,
            None => {
                let control = self.add(properties, "ctrlPr")?;
                self.run_properties(control, true)?;
            }
        }
        Ok(properties)
    }

    /// The argument `local` of a structure.
    fn argument(&mut self, parent: NodeId, local: &str, nodes: &[Node]) -> Result<(), OpcError> {
        let argument = self.add(parent, local)?;
        self.list(argument, nodes)
    }

    fn list(&mut self, parent: NodeId, nodes: &[Node]) -> Result<(), OpcError> {
        for node in nodes {
            if let Node::Run(run) = node {
                self.text(parent, run)?;
                continue;
            }
            let says = std::slice::from_ref(node);
            match self.old.iter().position(|o| o.says == says) {
                Some(found) => {
                    let old = self.old.remove(found);
                    self.copied(parent, old.node)?;
                }
                None => self.structure(parent, node)?,
            }
        }
        Ok(())
    }

    /// The runs of `run`, old ones where their text stands in it.
    fn text(&mut self, parent: NodeId, run: &MathRun) -> Result<(), OpcError> {
        let mut rest = run.text.as_str();
        let mut fresh = String::new();
        while let Some(next) = rest.chars().next() {
            let found = self
                .old
                .iter()
                .enumerate()
                .filter_map(|(index, old)| match &old.says[..] {
                    [Node::Run(o)] if o.style == run.style && rest.starts_with(&o.text) => {
                        Some((index, o.text.len()))
                    }
                    _ => None,
                })
                .max_by_key(|&(_, length)| length);
            match found {
                Some((index, length)) => {
                    self.new_run(parent, &std::mem::take(&mut fresh), run.style.normal)?;
                    let old = self.old.remove(index);
                    self.copied(parent, old.node)?;
                    rest = &rest[length..];
                }
                None => {
                    fresh.push(next);
                    rest = &rest[next.len_utf8()..];
                }
            }
        }
        self.new_run(parent, &fresh, run.style.normal)
    }

    fn new_run(&mut self, parent: NodeId, text: &str, normal: bool) -> Result<(), OpcError> {
        if text.is_empty() {
            return Ok(());
        }
        let run = self.add(parent, "r")?;
        // A run whose text changed keeps its look (bold, colour, size).
        if !normal && self.doc.name(parent).local != "fName" && self.restyle(run, text)? {
            let t = self.add(run, "t")?;
            return self.doc.set_text(t, text);
        }
        // A function's name, and text in quotes, stand upright.
        let in_name = self.doc.name(parent).local == "fName";
        if normal || in_name {
            let properties = self.add(run, "rPr")?;
            if normal {
                self.add(properties, "nor")?;
            } else {
                self.val(properties, "sty", "p")?;
            }
        }
        self.run_properties(run, !(normal || in_name))?;
        let t = self.add(run, "t")?;
        self.doc.set_text(t, text)
    }

    /// Gives `run` the properties of the old run its `text` was edited from:
    /// one that starts or ends the same way. `false` where there is none.
    fn restyle(&mut self, run: NodeId, text: &str) -> Result<bool, OpcError> {
        let like = |o: &str| {
            o.chars().next() == text.chars().next()
                || o.chars().next_back() == text.chars().next_back()
        };
        let found = self.old.iter().position(
            |old| matches!(&old.says[..], [Node::Run(o)] if !o.style.normal && like(&o.text)),
        );
        let Some(found) = found else {
            return Ok(false);
        };
        let old = self.old.remove(found).node;
        let properties: Vec<NodeId> = self
            .doc
            .children(old)
            .filter(|&c| self.doc.name(c).local == "rPr")
            .collect();
        for node in &properties {
            self.copied(run, *node)?;
        }
        Ok(!properties.is_empty())
    }

    fn structure(&mut self, parent: NodeId, node: &Node) -> Result<(), OpcError> {
        match node {
            Node::Run(run) => self.text(parent, run)?,
            Node::Resized { body, .. } => self.list(parent, body)?,
            Node::Fraction {
                kind,
                numerator,
                denominator,
                ..
            } => {
                let kind = match kind {
                    FractionKind::Bar => "bar",
                    FractionKind::Skewed => "skw",
                    FractionKind::Linear => "lin",
                    FractionKind::Stack => "noBar",
                };
                let f = self.add(parent, "f")?;
                self.properties(f, "fPr", &[("type", kind)])?;
                self.argument(f, "num", numerator)?;
                self.argument(f, "den", denominator)?;
            }
            Node::Scripts {
                base,
                lower,
                upper,
                before,
                ..
            } => {
                let (name, properties) = match (before, lower, upper) {
                    (true, ..) => ("sPre", "sPrePr"),
                    (false, Some(_), Some(_)) => ("sSubSup", "sSubSupPr"),
                    (false, Some(_), None) => ("sSub", "sSubPr"),
                    (false, None, _) => ("sSup", "sSupPr"),
                };
                let s = self.add(parent, name)?;
                self.properties(s, properties, &[])?;
                if !before {
                    self.argument(s, "e", base)?;
                }
                if lower.is_some() || *before {
                    self.argument(s, "sub", lower.as_deref().unwrap_or_default())?;
                }
                if upper.is_some() || *before {
                    self.argument(s, "sup", upper.as_deref().unwrap_or_default())?;
                }
                if *before {
                    self.argument(s, "e", base)?;
                }
            }
            Node::Radical { degree, body, .. } => {
                let rad = self.add(parent, "rad")?;
                let hide: &[(&str, &str)] = if degree.is_none() {
                    &[("degHide", "1")]
                } else {
                    &[]
                };
                self.properties(rad, "radPr", hide)?;
                self.argument(rad, "deg", degree.as_deref().unwrap_or_default())?;
                self.argument(rad, "e", body)?;
            }
            Node::Nary(n) => {
                let nary = self.add(parent, "nary")?;
                let operator = n.operator.to_string();
                let mut fill = vec![
                    ("chr", operator.as_str()),
                    ("limLoc", if n.under_over { "undOvr" } else { "subSup" }),
                ];
                if n.lower.is_none() {
                    fill.push(("subHide", "1"));
                }
                if n.upper.is_none() {
                    fill.push(("supHide", "1"));
                }
                self.properties(nary, "naryPr", &fill)?;
                self.argument(nary, "sub", n.lower.as_deref().unwrap_or_default())?;
                self.argument(nary, "sup", n.upper.as_deref().unwrap_or_default())?;
                self.argument(nary, "e", &n.body)?;
            }
            Node::Delimiter(d) => {
                let delimiter = self.add(parent, "d")?;
                let named = |c: Option<char>| c.map(String::from).unwrap_or_default();
                let (open, close) = (named(d.open), named(d.close));
                let separator = named(d.separator);
                let mut fill = vec![("begChr", open.as_str())];
                if d.parts.len() > 1 {
                    fill.push(("sepChr", separator.as_str()));
                }
                fill.push(("endChr", close.as_str()));
                self.properties(delimiter, "dPr", &fill)?;
                for part in &d.parts {
                    self.argument(delimiter, "e", part)?;
                }
            }
            Node::Function { name, argument } => {
                let func = self.add(parent, "func")?;
                self.properties(func, "funcPr", &[])?;
                self.argument(func, "fName", name)?;
                self.argument(func, "e", argument)?;
            }
            Node::Accent(a) => {
                let acc = self.add(parent, "acc")?;
                self.properties(acc, "accPr", &[("chr", &a.accent.to_string())])?;
                self.argument(acc, "e", &a.body)?;
            }
            Node::Bar { position, body, .. } => {
                let bar = self.add(parent, "bar")?;
                self.properties(bar, "barPr", &[("pos", end(*position))])?;
                self.argument(bar, "e", body)?;
            }
            Node::Limit {
                position,
                base,
                limit,
            } => {
                let (name, properties) = match position {
                    Position::Bottom => ("limLow", "limLowPr"),
                    Position::Top => ("limUpp", "limUppPr"),
                };
                let lim = self.add(parent, name)?;
                self.properties(lim, properties, &[])?;
                self.argument(lim, "e", base)?;
                self.argument(lim, "lim", limit)?;
            }
            Node::GroupCharacter {
                character,
                position,
                body,
                ..
            } => {
                let group = self.add(parent, "groupChr")?;
                let justified = match position {
                    Position::Top => "bot",
                    Position::Bottom => "top",
                };
                let fill = [
                    ("chr", &*character.to_string()),
                    ("pos", end(*position)),
                    ("vertJc", justified),
                ];
                self.properties(group, "groupChrPr", &fill)?;
                self.argument(group, "e", body)?;
            }
            Node::BorderBox(b) => {
                let boxed = self.add(parent, "borderBox")?;
                self.properties(boxed, "borderBoxPr", &[])?;
                self.argument(boxed, "e", &b.body)?;
            }
            Node::Boxed { body, .. } => {
                let boxed = self.add(parent, "box")?;
                self.properties(boxed, "boxPr", &[])?;
                self.argument(boxed, "e", body)?;
            }
            Node::Phantom(p) => {
                let phantom = self.add(parent, "phant")?;
                let show = if p.show { "1" } else { "0" };
                // A smash shows its base and takes away its height.
                let flat: &[(&str, &str)] = if p.show {
                    &[("show", show), ("zeroAsc", "1"), ("zeroDesc", "1")]
                } else {
                    &[("show", show)]
                };
                self.properties(phantom, "phantPr", flat)?;
                self.argument(phantom, "e", &p.body)?;
            }
            Node::Matrix { rows, .. } => {
                let matrix = self.add(parent, "m")?;
                let columns = rows.iter().map(Vec::len).max().unwrap_or(1).to_string();
                let properties = self.add(matrix, "mPr")?;
                let group = self.add(properties, "mcs")?;
                let column = self.add(group, "mc")?;
                let how = self.add(column, "mcPr")?;
                self.val(how, "count", &columns)?;
                self.val(how, "mcJc", "center")?;
                match self.control {
                    Some(control) => self.copied(properties, control)?,
                    None => {
                        let control = self.add(properties, "ctrlPr")?;
                        self.run_properties(control, true)?;
                    }
                }
                for row in rows {
                    let line = self.add(matrix, "mr")?;
                    for cell in row {
                        self.argument(line, "e", cell)?;
                    }
                }
            }
            Node::EquationArray { rows, .. } => {
                let array = self.add(parent, "eqArr")?;
                self.properties(array, "eqArrPr", &[])?;
                for row in rows {
                    self.argument(array, "e", row)?;
                }
            }
        }
        Ok(())
    }
}

fn end(position: Position) -> &'static str {
    match position {
        Position::Top => "top",
        Position::Bottom => "bot",
    }
}
