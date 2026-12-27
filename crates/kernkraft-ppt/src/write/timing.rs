// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The timing tree PowerPoint 2002 and later keep beside a slide (MS-PPT
//! section 2.8) as `p:timing` (ECMA-376 Part 1, 19.5). The two have the same
//! shape: a tree of time nodes, each with conditions, and behaviours at its
//! leaves. Time nodes are numbered as they are met, from one.

use std::collections::{BTreeMap, BTreeSet};

use crate::record::{kind, Record, Records};
use crate::style::TextColour;
use crate::write::links::Links;
use crate::write::look;
use crate::write::shapes::Relations;
use crate::write::xml::escape;
use crate::PptError;

/// Trees deeper than this are refused; they are read by recursion, and
/// PowerPoint's own nest about ten deep.
const MAX_DEPTH: usize = 64;

pub(crate) const MEDIA: &str = "playing a movie, sound or object in an animation";
pub(crate) const MISSING: &str = "an animation of something the deck does not hold";

/// `TimeNodeTypeEnum` (section 2.13.36).
const SEQUENCE: u32 = 1;
const BEHAVIOUR: u32 = 3;
const MEDIA_NODE: u32 = 4;

/// The flags of a TimeNodeAtom (section 2.8.17).
const HAS_FILL: u32 = 1 << 0;
const HAS_RESTART: u32 = 1 << 1;
const HAS_TYPE: u32 = 1 << 3;
const HAS_DURATION: u32 = 1 << 4;

/// The instances of a condition container (`ConditionEnum`).
const BEGIN: u16 = 1;
const END: u16 = 2;
const NEXT: u16 = 3;
const PREVIOUS: u16 = 4;
const END_SYNC: u16 = 5;

/// `TimePropertyID4TimeNode` (section 2.13.38).
mod node_property {
    pub const DISPLAY: u16 = 2;
    pub const MASTER_RELATION: u16 = 5;
    pub const EFFECT_ID: u16 = 9;
    pub const EFFECT_DIRECTION: u16 = 10;
    pub const EFFECT_CLASS: u16 = 11;
    pub const AFTER_EFFECT: u16 = 13;
    pub const TIME_FILTER: u16 = 16;
    pub const EVENT_FILTER: u16 = 17;
    pub const GROUP: u16 = 19;
    pub const NODE_TYPE: u16 = 20;
    pub const PLACEHOLDER: u16 = 21;
}

/// `TimePropertyID4TimeBehavior` (section 2.13.37).
mod behaviour_property {
    pub const RUNTIME: u16 = 2;
    pub const PATH_RELATIVE: u16 = 3;
    pub const COLOUR_MODEL: u16 = 4;
    pub const COLOUR_DIRECTION: u16 = 5;
    pub const OVERRIDE: u16 = 6;
    pub const PATH_ANGLE: u16 = 7;
    pub const PATH_CENTRE_X: u16 = 8;
    pub const PATH_CENTRE_Y: u16 = 9;
    pub const POINTS_TYPES: u16 = 10;
}

/// `presetClass` of `TimeEffectType` values (section 2.8.24).
const EFFECT_CLASSES: [&str; 6] = ["entr", "exit", "emph", "path", "verb", "mediacall"];

/// `nodeType` of `TimeEffectNodeType` values (section 2.8.28).
const NODE_TYPES: [&str; 9] = [
    "clickEffect",
    "withEffect",
    "afterEffect",
    "mainSeq",
    "interactiveSeq",
    "clickPar",
    "withGroup",
    "afterGroup",
    "tmRoot",
];

/// A time as a `TimeVariant` of a property (section 2.8.78).
#[derive(Debug, Clone, PartialEq)]
enum Value {
    Bool(bool),
    Int(i32),
    Float(f32),
    Text(String),
}

impl Value {
    fn read(record: &Record) -> Result<Option<Value>, PptError> {
        let [kind] = record.bytes::<1>(0)?;
        Ok(Some(match kind {
            0 => Value::Bool(record.bytes::<1>(1)?[0] != 0),
            1 => Value::Int(record.i32(1)?),
            2 => Value::Float(f32::from_le_bytes(record.bytes(1)?)),
            3 => {
                let units: Vec<u16> = record.data[1..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .take_while(|&u| u != 0)
                    .collect();
                Value::Text(String::from_utf16_lossy(&units))
            }
            _ => return Ok(None),
        }))
    }

    /// The value as a PresentationML animation value (19.5.93).
    fn element(&self) -> String {
        match self {
            Value::Bool(v) => format!("<p:boolVal val=\"{}\"/>", u8::from(*v)),
            Value::Int(v) => format!("<p:intVal val=\"{v}\"/>"),
            Value::Float(v) => format!("<p:fltVal val=\"{v}\"/>"),
            Value::Text(v) => format!("<p:strVal val=\"{}\"/>", escape(v)),
        }
    }
}

/// Variants by their instance.
type Values = BTreeMap<u16, Value>;

fn values(records: Records) -> Result<Values, PptError> {
    let mut out = BTreeMap::new();
    for record in records {
        let record = record?;
        if record.kind == kind::TIME_VARIANT {
            if let Some(value) = Value::read(&record)? {
                out.insert(record.instance, value);
            }
        }
    }
    Ok(out)
}

fn int(values: &Values, id: u16) -> Option<i32> {
    match values.get(&id)? {
        Value::Int(v) => Some(*v),
        Value::Bool(v) => Some(i32::from(*v)),
        _ => None,
    }
}

fn text(values: &Values, id: u16) -> Option<&str> {
    match values.get(&id)? {
        Value::Text(v) => Some(v),
        _ => None,
    }
}

fn number(values: &Values, id: u16) -> Option<f32> {
    match values.get(&id)? {
        Value::Float(v) => Some(*v),
        Value::Int(v) => Some(*v as f32),
        _ => None,
    }
}

/// An attribute, where there is a value.
fn attribute(name: &str, value: Option<impl std::fmt::Display>) -> String {
    value.map_or_else(String::new, |v| {
        format!(" {name}=\"{}\"", escape(&v.to_string()))
    })
}

/// An angle in degrees in the sixty thousandths of `ST_Angle`, and a part of
/// one, or a percentage, in the thousandths of `ST_PositiveFixedPercentage`.
fn angle(degrees: f32) -> i64 {
    (f64::from(degrees) * 60_000.0).round() as i64
}

fn thousandths(value: f32) -> i64 {
    (f64::from(value) * 1000.0).round() as i64
}

/// A time node's parts, in the order a container holds them.
#[derive(Default)]
struct Node<'a> {
    atom: Option<Record<'a>>,
    properties: Values,
    behaviour: Option<Record<'a>>,
    target: Option<Record<'a>>,
    iterate: Option<Record<'a>>,
    sequence: Option<Record<'a>>,
    conditions: Vec<Record<'a>>,
    modifiers: Vec<Record<'a>>,
    sub_effects: Vec<Record<'a>>,
    children: Vec<Record<'a>>,
}

impl<'a> Node<'a> {
    fn read(container: &Record<'a>) -> Result<Node<'a>, PptError> {
        let mut out = Node::default();
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::TIME_NODE_ATOM => out.atom = Some(record),
                kind::TIME_PROPERTIES => out.properties = values(record.children())?,
                kind::TIME_ANIMATE..=kind::TIME_COMMAND => out.behaviour = Some(record),
                kind::TIME_TARGET => out.target = Some(record),
                kind::TIME_ITERATE => out.iterate = Some(record),
                kind::TIME_SEQUENCE => out.sequence = Some(record),
                kind::TIME_CONDITION => out.conditions.push(record),
                kind::TIME_MODIFIER => out.modifiers.push(record),
                kind::TIME_SUB_EFFECT => out.sub_effects.push(record),
                kind::TIME_NODE => out.children.push(record),
                _ => {}
            }
        }
        Ok(out)
    }

    fn flags(&self) -> Result<u32, PptError> {
        self.atom.as_ref().map_or(Ok(0), |a| a.u32(28))
    }

    /// `TimeNodeTypeEnum`, parallel where not said.
    fn kind(&self) -> Result<u32, PptError> {
        match &self.atom {
            Some(atom) if self.flags()? & HAS_TYPE != 0 => atom.u32(8),
            _ => Ok(0),
        }
    }
}

pub(crate) struct Timing<'c, 'l> {
    /// Each shape's id in the page, by its id in the file.
    pub shapes: &'c BTreeMap<u32, u32>,
    /// The length of each paragraph of a shape's text, its break included,
    /// by the shape's id in the page.
    pub paragraphs: &'c BTreeMap<u32, Vec<u32>>,
    pub links: &'c mut Links<'l>,
    pub relations: &'c mut Relations,
    /// The last time node numbered.
    pub last: u32,
    pub lost: BTreeSet<&'static str>,
}

impl Timing<'_, '_> {
    /// `p:timing` of a tree and its builds, empty where nothing of it can be
    /// held.
    pub fn element(&mut self, root: &Record, builds: Option<&Record>) -> Result<String, PptError> {
        // A root with nothing under it animates nothing, which PowerPoint
        // writes as no timing at all.
        let Some(tree) = self
            .node(root, 0)?
            .filter(|tree| tree.contains("<p:childTnLst>"))
        else {
            return Ok(String::new());
        };
        let list = match builds {
            Some(builds) => self.builds(builds)?,
            None => String::new(),
        };
        Ok(format!(
            "<p:timing><p:tnLst>{tree}</p:tnLst>{list}</p:timing>"
        ))
    }

    /// The element of a time node, or nothing where it cannot be held.
    fn node(&mut self, container: &Record, depth: usize) -> Result<Option<String>, PptError> {
        if depth > MAX_DEPTH {
            return Err(PptError::Malformed("animations are nested too deeply"));
        }
        let node = Node::read(container)?;
        self.last += 1;
        let id = self.last;
        match node.kind()? {
            BEHAVIOUR => self.behaviour(&node, id, depth),
            MEDIA_NODE => {
                self.lost.insert(MEDIA);
                Ok(None)
            }
            kind => {
                let ctn = self.common(&node, id, depth)?;
                if kind != SEQUENCE {
                    return Ok(Some(format!("<p:par>{ctn}</p:par>")));
                }
                let mut attributes = String::new();
                if let Some(atom) = &node.sequence {
                    let flags = atom.u32(16)?;
                    if flags & 1 != 0 {
                        attributes += &format!(" concurrent=\"{}\"", atom.u32(0)?);
                    }
                    if flags & 2 != 0 && atom.u32(4)? == 1 {
                        attributes += " nextAc=\"seek\"";
                    }
                    if flags & 4 != 0 && atom.u32(8)? == 1 {
                        attributes += " prevAc=\"skipTimed\"";
                    }
                }
                let previous = self.conditions(&node, PREVIOUS, "p:prevCondLst")?;
                let next = self.conditions(&node, NEXT, "p:nextCondLst")?;
                Ok(Some(format!(
                    "<p:seq{attributes}>{ctn}{previous}{next}</p:seq>"
                )))
            }
        }
    }

    /// The attributes of a node's `p:cTn` after its id.
    fn attributes(&self, node: &Node) -> Result<String, PptError> {
        use node_property::*;
        let p = &node.properties;
        let flags = node.flags()?;
        let mut out = String::new();
        out += &attribute("presetID", int(p, EFFECT_ID));
        let class = int(p, EFFECT_CLASS)
            .and_then(|c| usize::try_from(c).ok()?.checked_sub(1))
            .and_then(|c| EFFECT_CLASSES.get(c));
        out += &attribute("presetClass", class);
        out += &attribute("presetSubtype", int(p, EFFECT_DIRECTION));
        if let Some(atom) = &node.atom {
            if flags & HAS_DURATION != 0 {
                let duration = atom.i32(24)?;
                if duration < 0 {
                    out += " dur=\"indefinite\"";
                } else {
                    out += &format!(" dur=\"{duration}\"");
                }
            }
            if flags & HAS_RESTART != 0 {
                let restart = match atom.u32(4)? {
                    1 => "always",
                    2 => "whenNotActive",
                    _ => "never",
                };
                out += &format!(" restart=\"{restart}\"");
            }
            if flags & HAS_FILL != 0 {
                let fill = match atom.u32(12)? {
                    1 | 4 => "remove",
                    2 => "freeze",
                    _ => "hold",
                };
                out += &format!(" fill=\"{fill}\"");
            }
        }
        out += &modifiers(&node.modifiers)?;
        out += &attribute("grpId", int(p, GROUP));
        out += &attribute("tmFilter", text(p, TIME_FILTER));
        out += &attribute("evtFilter", text(p, EVENT_FILTER));
        if int(p, DISPLAY) == Some(1) {
            out += " display=\"0\"";
        }
        out += match int(p, MASTER_RELATION) {
            Some(2) => " masterRel=\"sameClick\"",
            Some(_) => " masterRel=\"nextClick\"",
            None => "",
        };
        if int(p, AFTER_EFFECT) == Some(1) {
            out += " afterEffect=\"1\"";
        }
        if int(p, PLACEHOLDER) == Some(1) {
            out += " nodePh=\"1\"";
        }
        let node_type = int(p, NODE_TYPE)
            .and_then(|t| usize::try_from(t).ok()?.checked_sub(1))
            .and_then(|t| NODE_TYPES.get(t));
        out += &attribute("nodeType", node_type);
        Ok(out)
    }

    /// A node's `p:cTn`, with its conditions and children.
    fn common(&mut self, node: &Node, id: u32, depth: usize) -> Result<String, PptError> {
        let attributes = self.attributes(node)?;
        let mut inside = self.conditions(node, BEGIN, "p:stCondLst")?;
        inside += &self.conditions(node, END, "p:endCondLst")?;
        for record in &node.conditions {
            if record.instance == END_SYNC {
                if let Some((attributes, _)) = self.condition(record)? {
                    inside += &format!("<p:endSync{attributes}><p:rtn val=\"all\"/></p:endSync>");
                }
            }
        }
        if let Some(iterate) = &node.iterate {
            inside += &iteration(iterate)?;
        }
        let mut children = String::new();
        for child in &node.children {
            if let Some(element) = self.node(child, depth + 1)? {
                children += &element;
            }
        }
        if !children.is_empty() {
            inside += &format!("<p:childTnLst>{children}</p:childTnLst>");
        }
        let mut subordinate = String::new();
        for sub in &node.sub_effects {
            if let Some(element) = self.node(sub, depth + 1)? {
                subordinate += &element;
            }
        }
        if !subordinate.is_empty() {
            inside += &format!("<p:subTnLst>{subordinate}</p:subTnLst>");
        }
        Ok(if inside.is_empty() {
            format!("<p:cTn id=\"{id}\"{attributes}/>")
        } else {
            format!("<p:cTn id=\"{id}\"{attributes}>{inside}</p:cTn>")
        })
    }

    /// The list `tag` of a node's conditions of one instance.
    fn conditions(&mut self, node: &Node, instance: u16, tag: &str) -> Result<String, PptError> {
        let mut out = String::new();
        for record in &node.conditions {
            if record.instance != instance {
                continue;
            }
            if let Some((attributes, target)) = self.condition(record)? {
                out += &if target.is_empty() {
                    format!("<p:cond{attributes}/>")
                } else {
                    format!("<p:cond{attributes}>{target}</p:cond>")
                };
            }
        }
        Ok(if out.is_empty() {
            out
        } else {
            format!("<{tag}>{out}</{tag}>")
        })
    }

    /// A condition's attributes and target (section 2.8.75), or nothing where
    /// its target is not on the page.
    fn condition(&mut self, container: &Record) -> Result<Option<(String, String)>, PptError> {
        let atom = container
            .child(kind::TIME_CONDITION_ATOM)?
            .ok_or(PptError::Malformed("a time condition has no atom"))?;
        let event = match atom.u32(4)? {
            1 => Some("onBegin"),
            3 => Some("begin"),
            4 => Some("end"),
            5 => Some("onClick"),
            7 => Some("onMouseOver"),
            9 => Some("onNext"),
            10 => Some("onPrev"),
            11 => Some("onStopAudio"),
            _ => None,
        };
        let delay = atom.i32(12)?;
        let mut attributes = attribute("evt", event);
        if delay == -1 {
            attributes += " delay=\"indefinite\"";
        } else {
            attributes += &format!(" delay=\"{delay}\"");
        }
        // `TriggerObjectEnum` (section 2.13.35).
        let target = match atom.u32(0)? {
            1 => {
                let target = match container.child(kind::TIME_TARGET)? {
                    Some(target) => self.target(&target)?,
                    None => None,
                };
                match target {
                    Some(target) => target,
                    None => return Ok(None),
                }
            }
            2 => format!("<p:tn val=\"{}\"/>", atom.u32(8)?),
            3 => "<p:rtn val=\"all\"/>".to_owned(),
            _ => String::new(),
        };
        Ok(Some((attributes, target)))
    }

    /// `p:tgtEl` of a ClientVisualElementContainer (section 2.8.44), or
    /// nothing where what it names is not on the page.
    fn target(&mut self, container: &Record) -> Result<Option<String>, PptError> {
        if container.child(kind::PAGE_TARGET_ATOM)?.is_some() {
            return Ok(Some("<p:tgtEl><p:sldTgt/></p:tgtEl>".to_owned()));
        }
        let Some(atom) = container.child(kind::SHAPE_TARGET_ATOM)? else {
            self.lost.insert(MISSING);
            return Ok(None);
        };
        let (visual, reference, id) = (atom.u32(0)?, atom.u32(4)?, atom.u32(8)?);
        let (begin, end) = (atom.i32(12)?, atom.i32(16)?);
        // A sound of the collection rather than a shape (`ElementTypeEnum`).
        if reference == 2 {
            return Ok(self.links.sound(id, self.relations).map(|(embed, name)| {
                format!(
                    "<p:tgtEl><p:sndTgt r:embed=\"{embed}\" name=\"{}\"/></p:tgtEl>",
                    escape(&name)
                )
            }));
        }
        let Some(&shape) = self.shapes.get(&id) else {
            self.lost.insert(MISSING);
            return Ok(None);
        };
        // `TimeVisualElementEnum` (section 2.13.40).
        let part = match visual {
            0 => String::new(),
            2 => self.text_range(shape, begin, end),
            6 => "<p:bg/>".to_owned(),
            8 => {
                let last = self
                    .paragraphs
                    .get(&shape)
                    .map_or(0, |p| p.len().saturating_sub(1));
                format!("<p:txEl><p:pRg st=\"0\" end=\"{last}\"/></p:txEl>")
            }
            _ => {
                self.lost.insert(MEDIA);
                return Ok(None);
            }
        };
        Ok(Some(if part.is_empty() {
            format!("<p:tgtEl><p:spTgt spid=\"{shape}\"/></p:tgtEl>")
        } else {
            format!("<p:tgtEl><p:spTgt spid=\"{shape}\">{part}</p:spTgt></p:tgtEl>")
        }))
    }

    /// The characters from `begin` up to `end` of a shape's text: whole
    /// paragraphs where they are, else characters, whose last is included.
    fn text_range(&self, shape: u32, begin: i32, end: i32) -> String {
        let mut start = 0_i64;
        let mut first = None;
        let lengths = self.paragraphs.get(&shape).map_or(&[][..], Vec::as_slice);
        for (n, &length) in lengths.iter().enumerate() {
            if start == i64::from(begin) {
                first = Some(n);
            }
            start += i64::from(length);
            if let (Some(first), true) = (first, start == i64::from(end)) {
                return format!("<p:txEl><p:pRg st=\"{first}\" end=\"{n}\"/></p:txEl>");
            }
        }
        let begin = begin.max(0);
        let last = end.saturating_sub(1).max(begin);
        format!("<p:txEl><p:charRg st=\"{begin}\" end=\"{last}\"/></p:txEl>")
    }

    /// A behaviour node: the behaviour's element, its common part holding the
    /// node's `p:cTn`.
    fn behaviour(
        &mut self,
        node: &Node,
        id: u32,
        depth: usize,
    ) -> Result<Option<String>, PptError> {
        let Some(behaviour) = &node.behaviour else {
            return Ok(None);
        };
        if behaviour.kind == kind::TIME_COMMAND {
            // Commands play media and objects, which the deck keeps as their
            // pictures.
            self.lost.insert(MEDIA);
            return Ok(None);
        }
        let Some(common) = behaviour.child(kind::TIME_BEHAVIOR)? else {
            return Ok(None);
        };
        let mut names = Vec::new();
        let mut properties = Values::new();
        let mut target = None;
        let mut flags = 0;
        let mut additive = 0;
        for record in common.children() {
            let record = record?;
            match record.kind {
                kind::TIME_BEHAVIOR_ATOM => {
                    flags = record.u32(0)?;
                    additive = record.u32(4)?;
                }
                kind::TIME_STRINGS => names = values(record.children())?.into_values().collect(),
                kind::TIME_PROPERTIES => properties = values(record.children())?,
                kind::TIME_TARGET => {
                    target = match self.target(&record)? {
                        Some(target) => Some(target),
                        None => return Ok(None),
                    };
                }
                _ => {}
            }
        }
        // The names of a string list share an instance, so they are read in
        // order.
        if let Some(list) = common.child(kind::TIME_STRINGS)? {
            names = Vec::new();
            for record in list.children() {
                if let Some(value) = Value::read(&record?)? {
                    names.push(value);
                }
            }
        }
        let Some(target) = target else {
            return Ok(None);
        };
        let mut cbhvr = String::new();
        if flags & 1 != 0 {
            cbhvr += if additive == 0 {
                " additive=\"base\""
            } else {
                " additive=\"sum\""
            };
        }
        if int(&properties, behaviour_property::OVERRIDE) == Some(1) {
            cbhvr += " override=\"childStyle\"";
        }
        cbhvr += &attribute("rctx", text(&properties, behaviour_property::RUNTIME));
        let listed: String = names
            .iter()
            .filter_map(|n| match n {
                Value::Text(name) => Some(format!("<p:attrName>{}</p:attrName>", escape(name))),
                _ => None,
            })
            .collect();
        let listed = if listed.is_empty() {
            listed
        } else {
            format!("<p:attrNameLst>{listed}</p:attrNameLst>")
        };
        let ctn = self.common(node, id, depth)?;
        let cbhvr = format!("<p:cBhvr{cbhvr}>{ctn}{target}{listed}</p:cBhvr>");
        Ok(match behaviour.kind {
            kind::TIME_SET => Some(set(behaviour, &cbhvr)?),
            kind::TIME_ANIMATE => Some(animate(behaviour, &cbhvr)?),
            kind::TIME_EFFECT => Some(effect(behaviour, &cbhvr)?),
            kind::TIME_MOTION => Some(motion(behaviour, &properties, &cbhvr)?),
            kind::TIME_ROTATION => Some(rotation(behaviour, &cbhvr)?),
            kind::TIME_SCALE => Some(scale(behaviour, &cbhvr)?),
            kind::TIME_COLOR => Some(colour(behaviour, &properties, &cbhvr)?),
            _ => None,
        })
    }

    /// `p:bldLst` of the paragraph builds (section 2.8.4) whose shapes are on
    /// the page.
    fn builds(&self, list: &Record) -> Result<String, PptError> {
        let mut out = String::new();
        let mut seen = BTreeSet::new();
        for build in list.children() {
            let build = build?;
            if build.kind != kind::PARA_BUILD {
                continue;
            }
            let (Some(atom), Some(para)) = (
                build.child(kind::BUILD_ATOM)?,
                build.child(kind::PARA_BUILD_ATOM)?,
            ) else {
                continue;
            };
            let group = atom.u32(4)?;
            let Some(&shape) = self.shapes.get(&atom.u32(8)?) else {
                continue;
            };
            if !seen.insert((shape, group)) {
                continue;
            }
            let [background, reverse, set_background, automatic] = para.bytes::<4>(8)?;
            let mut attributes = format!(" spid=\"{shape}\" grpId=\"{group}\"");
            // `ParaBuildEnum` (section 2.13.18); a whole shape is the default.
            match para.u32(0)? {
                0 => attributes += " build=\"allAtOnce\"",
                1 => {
                    attributes += " build=\"p\"";
                    let level = para.u32(4)?;
                    if level > 1 {
                        attributes += &format!(" bldLvl=\"{level}\"");
                    }
                }
                2 => attributes += " build=\"cust\"",
                _ => {}
            }
            if reverse != 0 {
                attributes += " rev=\"1\"";
            }
            if automatic != 0 {
                attributes += &format!(" advAuto=\"{}\"", para.u32(12)?);
            }
            if background != 0 {
                attributes += " animBg=\"1\"";
            }
            if set_background != 0 {
                attributes += " autoUpdateAnimBg=\"0\"";
            }
            out += &format!("<p:bldP{attributes}/>");
        }
        Ok(if out.is_empty() {
            out
        } else {
            format!("<p:bldLst>{out}</p:bldLst>")
        })
    }
}

/// The attributes a node's modifiers set (section 2.8.77), each a number in
/// the bytes of an integer.
fn modifiers(records: &[Record]) -> Result<String, PptError> {
    let mut out = String::new();
    for record in records {
        let value = f32::from_le_bytes(record.bytes(4)?);
        let whole = !value.is_finite() || value < 0.0;
        out += &match record.u32(0)? {
            0 if whole => " repeatCount=\"indefinite\"".to_owned(),
            0 if value != 1.0 => format!(" repeatCount=\"{}\"", thousandths(value)),
            1 if whole => " repeatDur=\"indefinite\"".to_owned(),
            1 if value > 0.0 => format!(" repeatDur=\"{value}\""),
            2 if !whole && value != 1.0 && value > 0.0 => {
                format!(" spd=\"{}\"", thousandths(value * 100.0))
            }
            3 if value > 0.0 => format!(" accel=\"{}\"", thousandths(value * 100.0)),
            4 if value > 0.0 => format!(" decel=\"{}\"", thousandths(value * 100.0)),
            5 if record.u32(4)? != 0 => " autoRev=\"1\"".to_owned(),
            _ => String::new(),
        };
    }
    Ok(out)
}

/// `p:iterate` of a TimeIterateDataAtom (section 2.8.73).
fn iteration(atom: &Record) -> Result<String, PptError> {
    let flags = atom.u32(16)?;
    let used = |bit: u32| flags & (1 << bit) != 0;
    let kind = if used(1) { atom.u32(4)? } else { 0 };
    let kind = match kind {
        1 => "wd",
        2 => "lt",
        _ => return Ok(String::new()),
    };
    let backwards = if used(0) && atom.u32(8)? == 0 {
        " backwards=\"1\""
    } else {
        ""
    };
    let interval = if used(2) { atom.u32(0)? } else { 0 };
    // Tenths of a percent of the duration, or milliseconds.
    let step = if used(3) && atom.u32(12)? == 1 {
        format!("<p:tmPct val=\"{}\"/>", u64::from(interval) * 100)
    } else {
        format!("<p:tmAbs val=\"{interval}\"/>")
    };
    Ok(format!(
        "<p:iterate type=\"{kind}\"{backwards}>{step}</p:iterate>"
    ))
}

fn set(behaviour: &Record, cbhvr: &str) -> Result<String, PptError> {
    let held = values(behaviour.children())?;
    let to = held
        .get(&1)
        .map_or_else(String::new, |v| format!("<p:to>{}</p:to>", v.element()));
    Ok(format!("<p:set>{cbhvr}{to}</p:set>"))
}

fn animate(behaviour: &Record, cbhvr: &str) -> Result<String, PptError> {
    let atom = behaviour
        .child(kind::TIME_ANIMATE_ATOM)?
        .ok_or(PptError::Malformed("an animation has no atom"))?;
    let flags = atom.u32(4)?;
    let used = |bit: u32| flags & (1 << bit) != 0;
    let held = values(behaviour.children())?;
    let mut attributes = String::new();
    for (bit, name, instance) in [(0, "by", 1), (1, "from", 2), (2, "to", 3)] {
        if used(bit) {
            attributes += &attribute(name, text(&held, instance));
        }
    }
    if used(3) {
        let mode = match atom.u32(0)? {
            0 => "discrete",
            2 => "fmla",
            _ => "lin",
        };
        attributes += &format!(" calcmode=\"{mode}\"");
    }
    if used(5) {
        let kind = match atom.u32(8)? {
            0 => "str",
            2 => "clr",
            _ => "num",
        };
        attributes += &format!(" valueType=\"{kind}\"");
    }
    let points = match behaviour.child(kind::TIME_VALUES)? {
        Some(list) if used(4) => points(&list)?,
        _ => String::new(),
    };
    Ok(format!("<p:anim{attributes}>{cbhvr}{points}</p:anim>"))
}

/// `p:tavLst` of a list of key points (section 2.8.31): each a time atom,
/// then its value and formula.
fn points(list: &Record) -> Result<String, PptError> {
    let mut entries: Vec<(i32, Values)> = Vec::new();
    for record in list.children() {
        let record = record?;
        match record.kind {
            kind::TIME_VALUE_ATOM => entries.push((record.i32(0)?, Values::new())),
            kind::TIME_VARIANT => {
                if let (Some((_, held)), Some(value)) = (entries.last_mut(), Value::read(&record)?)
                {
                    held.insert(record.instance, value);
                }
            }
            _ => {}
        }
    }
    let count = entries.len();
    let out: String = entries
        .iter()
        .enumerate()
        .map(|(n, (time, held))| {
            // Thousandths of the whole; -1000 spreads the points evenly.
            let at = if *time < 0 {
                i64::try_from(n * 100_000 / count.saturating_sub(1).max(1)).unwrap_or(0)
            } else {
                i64::from(*time) * 100
            };
            let formula = text(held, 1).filter(|f| !f.is_empty());
            let formula = attribute("fmla", formula);
            let value = held
                .get(&0)
                .map_or_else(String::new, |v| format!("<p:val>{}</p:val>", v.element()));
            format!("<p:tav tm=\"{at}\"{formula}>{value}</p:tav>")
        })
        .collect();
    Ok(if out.is_empty() {
        out
    } else {
        format!("<p:tavLst>{out}</p:tavLst>")
    })
}

fn effect(behaviour: &Record, cbhvr: &str) -> Result<String, PptError> {
    let atom = behaviour
        .child(kind::TIME_EFFECT_ATOM)?
        .ok_or(PptError::Malformed("an effect has no atom"))?;
    let flags = atom.u32(0)?;
    let held = values(behaviour.children())?;
    let direction = if flags & 1 != 0 && atom.u32(4)? == 1 {
        "out"
    } else {
        "in"
    };
    let filter = attribute("filter", text(&held, 1).filter(|_| flags & 2 != 0));
    let progress = number(&held, 2)
        .filter(|_| flags & 4 != 0)
        .map_or_else(String::new, |v| {
            format!("<p:progress><p:fltVal val=\"{v}\"/></p:progress>")
        });
    Ok(format!(
        "<p:animEffect transition=\"{direction}\"{filter}>{cbhvr}{progress}</p:animEffect>"
    ))
}

fn motion(behaviour: &Record, properties: &Values, cbhvr: &str) -> Result<String, PptError> {
    use behaviour_property::*;
    let atom = behaviour
        .child(kind::TIME_MOTION_ATOM)?
        .ok_or(PptError::Malformed("a motion has no atom"))?;
    let flags = atom.u32(0)?;
    let used = |bit: u32| flags & (1 << bit) != 0;
    let held = values(behaviour.children())?;
    let float = |at: usize| atom.bytes(at).map(f32::from_le_bytes);
    // `behaviorOrigin`: the slide's corner, or the object's own place.
    let origin = if used(3) && atom.u32(28)? < 2 {
        "parent"
    } else {
        "layout"
    };
    let mut attributes = format!(" origin=\"{origin}\"");
    attributes += &attribute("path", text(&held, 1).filter(|_| used(4)));
    attributes += match int(properties, PATH_RELATIVE) {
        Some(1) => " pathEditMode=\"relative\"",
        Some(_) => " pathEditMode=\"fixed\"",
        None => "",
    };
    attributes += &attribute("rAng", number(properties, PATH_ANGLE).map(angle));
    attributes += &attribute("ptsTypes", text(properties, POINTS_TYPES));
    let mut inside = cbhvr.to_owned();
    // A point in percentages of the slide.
    for (bit, name, at) in [(0, "by", 4), (1, "from", 12), (2, "to", 20)] {
        if used(bit) {
            inside += &format!(
                "<p:{name} x=\"{}\" y=\"{}\"/>",
                thousandths(float(at)? * 100.0),
                thousandths(float(at + 4)? * 100.0)
            );
        }
    }
    if let (Some(x), Some(y)) = (
        number(properties, PATH_CENTRE_X),
        number(properties, PATH_CENTRE_Y),
    ) {
        inside += &format!(
            "<p:rCtr x=\"{}\" y=\"{}\"/>",
            thousandths(x * 100.0),
            thousandths(y * 100.0)
        );
    }
    Ok(format!("<p:animMotion{attributes}>{inside}</p:animMotion>"))
}

fn rotation(behaviour: &Record, cbhvr: &str) -> Result<String, PptError> {
    let atom = behaviour
        .child(kind::TIME_ROTATION_ATOM)?
        .ok_or(PptError::Malformed("a rotation has no atom"))?;
    let flags = atom.u32(0)?;
    // Counter-clockwise turns by a negative angle.
    let sense = if flags & 8 != 0 && atom.u32(16)? == 1 {
        -1.0
    } else {
        1.0
    };
    let mut attributes = String::new();
    for (bit, name, at) in [(1, "by", 4), (2, "from", 8), (4, "to", 12)] {
        if flags & bit != 0 {
            let degrees = f32::from_le_bytes(atom.bytes(at)?);
            let degrees = if name == "by" {
                degrees * sense
            } else {
                degrees
            };
            attributes += &format!(" {name}=\"{}\"", angle(degrees));
        }
    }
    Ok(format!("<p:animRot{attributes}>{cbhvr}</p:animRot>"))
}

fn scale(behaviour: &Record, cbhvr: &str) -> Result<String, PptError> {
    let atom = behaviour
        .child(kind::TIME_SCALE_ATOM)?
        .ok_or(PptError::Malformed("a scaling has no atom"))?;
    let flags = atom.u32(0)?;
    let float = |at: usize| atom.bytes(at).map(f32::from_le_bytes);
    let zoom = if flags & 8 != 0 && atom.bytes::<1>(28)?[0] != 0 {
        " zoomContents=\"1\""
    } else {
        ""
    };
    let mut inside = cbhvr.to_owned();
    for (bit, name, at) in [(1, "by", 4), (2, "from", 12), (4, "to", 20)] {
        if flags & bit != 0 {
            inside += &format!(
                "<p:{name} x=\"{}\" y=\"{}\"/>",
                thousandths(float(at)?),
                thousandths(float(at + 4)?)
            );
        }
    }
    Ok(format!("<p:animScale{zoom}>{inside}</p:animScale>"))
}

/// A `TimeAnimateColor` or `TimeAnimateColorBy` (sections 2.8.55 to 2.8.60):
/// its model, then three numbers.
fn colour_value(atom: &Record, at: usize, by: bool) -> Result<String, PptError> {
    let model = atom.u32(at)?;
    let parts = [atom.i32(at + 4)?, atom.i32(at + 8)?, atom.i32(at + 12)?];
    // Offsets and levels run over 255.
    let percentage = |v: i32| i64::from(v) * 100_000 / 255;
    Ok(match model {
        0 if by => format!(
            "<p:rgb r=\"{}\" g=\"{}\" b=\"{}\"/>",
            percentage(parts[0]),
            percentage(parts[1]),
            percentage(parts[2])
        ),
        1 => format!(
            "<p:hsl h=\"{}\" s=\"{}\" l=\"{}\"/>",
            i64::from(parts[0]) * 360 * 60_000 / 255,
            percentage(parts[1]),
            percentage(parts[2])
        ),
        2 => {
            let slot = u8::try_from(parts[0]).unwrap_or(1);
            look::text_colour(TextColour::Scheme(slot))
        }
        _ => {
            let channel = |v: i32| u8::try_from(v.clamp(0, 255)).unwrap_or(0);
            look::text_colour(TextColour::Rgb([
                channel(parts[0]),
                channel(parts[1]),
                channel(parts[2]),
            ]))
        }
    })
}

fn colour(behaviour: &Record, properties: &Values, cbhvr: &str) -> Result<String, PptError> {
    let atom = behaviour
        .child(kind::TIME_COLOR_ATOM)?
        .ok_or(PptError::Malformed("a colour change has no atom"))?;
    let flags = atom.u32(0)?;
    let space = match int(properties, behaviour_property::COLOUR_MODEL) {
        Some(1) if flags & 8 != 0 => "hsl",
        _ => "rgb",
    };
    let direction = match int(properties, behaviour_property::COLOUR_DIRECTION) {
        Some(1) if flags & 16 != 0 => " dir=\"ccw\"",
        Some(_) if flags & 16 != 0 => " dir=\"cw\"",
        _ => "",
    };
    let mut inside = cbhvr.to_owned();
    for (bit, name, at, by) in [
        (1, "by", 4, true),
        (2, "from", 20, false),
        (4, "to", 36, false),
    ] {
        if flags & bit != 0 {
            inside += &format!("<p:{name}>{}</p:{name}>", colour_value(&atom, at, by)?);
        }
    }
    Ok(format!(
        "<p:animClr clrSpc=\"{space}\"{direction}>{inside}</p:animClr>"
    ))
}
