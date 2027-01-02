// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A slide's animations and transition written in place (ECMA-376 Part 1,
//! 19.3 and 19.5; MS-PPTX 2010 and 2012 transitions), and the deck's custom
//! shows (19.2.1.7). An effect is moved whole, with whatever it holds, and the
//! groups that say when effects start are rebuilt round them.

use std::collections::{BTreeSet, HashMap, HashSet};

use kernkraft_opc::{Limits, Name, NodeId, PartName, Relationship, XmlDoc};

use super::timing_types::{
    CustomShowOp, EffectClass, EffectStart, MediaChange, TimingOp, TransitionChange,
};
use super::wrapped;
use super::{relate, Changed, Drafts, EditSession};
use crate::clips::{self, ClipKind};
use crate::deck::Part;
use crate::transition::FAST;
use crate::ClipStart;
use crate::{shapes, xml, Deck, PptxError, SlideId, Transition, TransitionKind};

#[derive(Debug, Clone, PartialEq)]
pub struct EffectInfo {
    pub shape: u32,
    /// The first and last paragraph it takes, where not the whole shape.
    pub paragraphs: Option<(u32, u32)>,
    /// The shape whose click runs it, outside the main sequence.
    pub trigger: Option<u32>,
    pub start: EffectStart,
    pub class: EffectClass,
    pub preset: u32,
    /// Kern's name for the preset, where it has one.
    pub effect: Option<String>,
    pub option: Option<String>,
    /// Milliseconds.
    pub duration: f64,
    pub delay: f64,
    pub path: Option<String>,
}

/// A preset Kern can write: its class, name, `presetID`, options (name and
/// `presetSubtype`, the first the default) and default milliseconds.
struct Preset {
    class: EffectClass,
    name: &'static str,
    id: u32,
    options: &'static [(&'static str, u32)],
    duration: u32,
}

const fn preset(
    class: EffectClass,
    name: &'static str,
    id: u32,
    options: &'static [(&'static str, u32)],
    duration: u32,
) -> Preset {
    Preset {
        class,
        name,
        id,
        options,
        duration,
    }
}

const NONE: &[(&str, u32)] = &[("", 0)];
const SIDES: &[(&str, u32)] = &[("bottom", 4), ("left", 8), ("right", 2), ("top", 1)];
const SPLITS: &[(&str, u32)] = &[
    ("verticalIn", 21),
    ("horizontalIn", 26),
    ("verticalOut", 37),
    ("horizontalOut", 42),
];
const CIRCLES: &[(&str, u32)] = &[("in", 16), ("out", 32)];
const SPOKES: &[(&str, u32)] = &[("1", 1), ("2", 2), ("3", 3), ("4", 4), ("8", 8)];
const BARS: &[(&str, u32)] = &[("horizontal", 10), ("vertical", 5)];
const ZOOMS: &[(&str, u32)] = &[("in", 16)];
const TURNS: &[(&str, u32)] = &[("clockwise", 0), ("counterclockwise", 1)];
const SIZES: &[(&str, u32)] = &[("larger", 0), ("smaller", 1)];
const SHARES: &[(&str, u32)] = &[("50", 0), ("25", 1), ("75", 2)];
const BOARDS: &[(&str, u32)] = &[("across", 10), ("down", 5)];
const STRIPS: &[(&str, u32)] = &[
    ("leftDown", 12),
    ("leftUp", 9),
    ("rightDown", 6),
    ("rightUp", 3),
];

const fn both(name: &'static str, id: u32, options: &'static [(&'static str, u32)]) -> [Preset; 2] {
    [
        preset(EffectClass::Entrance, name, id, options, 500),
        preset(EffectClass::Exit, name, id, options, 500),
    ]
}

/// The presets, by class.
fn presets() -> Vec<Preset> {
    let mut all = Vec::new();
    for pair in [
        both("appear", 1, NONE),
        both("flyIn", 2, SIDES),
        both("blinds", 3, BARS),
        both("box", 4, CIRCLES),
        both("checkerboard", 5, BOARDS),
        both("diamond", 8, CIRCLES),
        both("dissolve", 9, NONE),
        both("plus", 13, CIRCLES),
        both("strips", 18, STRIPS),
        both("wedge", 20, NONE),
        both("circle", 6, CIRCLES),
        both("fade", 10, NONE),
        both("randomBars", 14, BARS),
        both("split", 16, SPLITS),
        both("wheel", 21, SPOKES),
        both("wipe", 22, SIDES),
        both("zoom", 23, ZOOMS),
    ] {
        all.extend(pair);
    }
    all.extend([
        // Float up and down take each other's number on the way out.
        preset(EffectClass::Entrance, "floatUp", 42, NONE, 1000),
        preset(EffectClass::Entrance, "floatDown", 47, NONE, 1000),
        preset(EffectClass::Exit, "floatDown", 42, NONE, 1000),
        preset(EffectClass::Exit, "floatUp", 47, NONE, 1000),
        preset(EffectClass::Emphasis, "growShrink", 6, SIZES, 2000),
        preset(EffectClass::Emphasis, "spin", 8, TURNS, 2000),
        preset(EffectClass::Emphasis, "transparency", 9, SHARES, 500),
        preset(EffectClass::Path, "custom", 0, NONE, 2000),
    ]);
    all
}

fn class_name(class: EffectClass) -> &'static str {
    match class {
        EffectClass::Entrance => "entr",
        EffectClass::Emphasis => "emph",
        EffectClass::Exit => "exit",
        EffectClass::Path => "path",
        EffectClass::Media => "mediacall",
    }
}

fn node_type(start: EffectStart) -> &'static str {
    match start {
        EffectStart::OnClick => "clickEffect",
        EffectStart::WithPrevious => "withEffect",
        EffectStart::AfterPrevious => "afterEffect",
    }
}

/// The behaviours of a preset over `duration` milliseconds on the shape, or
/// on one paragraph of its text.
fn behaviours(
    found: &Preset,
    option: &str,
    shape: u32,
    paragraph: Option<u32>,
    duration: f64,
) -> String {
    let text = paragraph.map_or_else(String::new, |p| {
        format!("<p:txEl><p:pRg st=\"{p}\" end=\"{p}\"/></p:txEl>")
    });
    let target = format!("<p:tgtEl><p:spTgt spid=\"{shape}\">{text}</p:spTgt></p:tgtEl>");
    let names = |attributes: &[&str]| {
        let names: String = attributes
            .iter()
            .map(|a| format!("<p:attrName>{a}</p:attrName>"))
            .collect();
        format!("<p:attrNameLst>{names}</p:attrNameLst>")
    };
    let set = |attribute: &str, value: &str, delay: f64| {
        format!(
            "<p:set><p:cBhvr><p:cTn id=\"0\" dur=\"1\" fill=\"hold\"><p:stCondLst><p:cond delay=\"{delay}\"/></p:stCondLst></p:cTn>{target}{}</p:cBhvr><p:to><p:strVal val=\"{value}\"/></p:to></p:set>",
            names(&[attribute])
        )
    };
    let filter = |way: &str, name: &str| {
        format!(
            "<p:animEffect transition=\"{way}\" filter=\"{name}\"><p:cBhvr><p:cTn id=\"0\" dur=\"{duration}\"/>{target}</p:cBhvr></p:animEffect>"
        )
    };
    let anim = |attribute: &str, from: &str, to: &str| {
        format!(
            "<p:anim calcmode=\"lin\" valueType=\"num\"><p:cBhvr additive=\"base\"><p:cTn id=\"0\" dur=\"{duration}\" fill=\"hold\"/>{target}{}</p:cBhvr><p:tavLst><p:tav tm=\"0\"><p:val><p:strVal val=\"{from}\"/></p:val></p:tav><p:tav tm=\"100000\"><p:val><p:strVal val=\"{to}\"/></p:val></p:tav></p:tavLst></p:anim>",
            names(&[attribute])
        )
    };
    let out = found.class == EffectClass::Exit;
    let way = if out { "out" } else { "in" };
    // Entrances show the shape and then move; exits move and then hide it.
    let wrap = |moves: String| match found.class {
        EffectClass::Entrance => set("style.visibility", "visible", 0.0) + &moves,
        EffectClass::Exit => moves + &set("style.visibility", "hidden", (duration - 1.0).max(0.0)),
        _ => moves,
    };
    let order = |from: &str, to: &str| {
        if out {
            (to.to_owned(), from.to_owned())
        } else {
            (from.to_owned(), to.to_owned())
        }
    };
    match found.name {
        "appear" => set(
            "style.visibility",
            if out { "hidden" } else { "visible" },
            0.0,
        ),
        "fade" => wrap(filter(way, "fade")),
        "wipe" => wrap(filter(
            way,
            match option {
                "left" => "wipe(left)",
                "right" => "wipe(right)",
                "top" => "wipe(up)",
                _ => "wipe(down)",
            },
        )),
        "split" => wrap(filter(
            way,
            match option {
                "horizontalIn" => "barn(inHorizontal)",
                "verticalOut" => "barn(outVertical)",
                "horizontalOut" => "barn(outHorizontal)",
                _ => "barn(inVertical)",
            },
        )),
        "circle" | "box" | "diamond" | "plus" | "blinds" | "checkerboard" => {
            wrap(filter(way, &format!("{}({option})", found.name)))
        }
        "dissolve" | "wedge" => wrap(filter(way, found.name)),
        "strips" => wrap(filter(
            way,
            match option {
                "leftUp" => "strips(upLeft)",
                "rightDown" => "strips(downRight)",
                "rightUp" => "strips(upRight)",
                _ => "strips(downLeft)",
            },
        )),
        "floatUp" | "floatDown" => {
            // Where it floats from, or to on the way out.
            let beside = if (found.name == "floatUp") != out {
                "#ppt_y+.1"
            } else {
                "#ppt_y-.1"
            };
            let (y0, y1) = order(beside, "#ppt_y");
            wrap(filter(way, "fade") + &anim("ppt_x", "#ppt_x", "#ppt_x") + &anim("ppt_y", &y0, &y1))
        }
        "wheel" => wrap(filter(way, &format!("wheel({option})"))),
        "randomBars" => wrap(filter(way, &format!("randombar({option})"))),
        "flyIn" => {
            let (x, y) = match option {
                "left" => (("0-#ppt_w/2", "#ppt_x"), ("#ppt_y", "#ppt_y")),
                "right" => (("1+#ppt_w/2", "#ppt_x"), ("#ppt_y", "#ppt_y")),
                "top" => (("#ppt_x", "#ppt_x"), ("0-#ppt_h/2", "#ppt_y")),
                _ => (("#ppt_x", "#ppt_x"), ("1+#ppt_h/2", "#ppt_y")),
            };
            let (x0, x1) = order(x.0, x.1);
            let (y0, y1) = order(y.0, y.1);
            wrap(anim("ppt_x", &x0, &x1) + &anim("ppt_y", &y0, &y1))
        }
        "zoom" => {
            let (w0, w1) = order("0", "#ppt_w");
            let (h0, h1) = order("0", "#ppt_h");
            wrap(anim("ppt_w", &w0, &w1) + &anim("ppt_h", &h0, &h1))
        }
        "spin" => {
            let by = if option == "counterclockwise" { -21_600_000 } else { 21_600_000 };
            format!(
                "<p:animRot by=\"{by}\"><p:cBhvr><p:cTn id=\"0\" dur=\"{duration}\" fill=\"hold\"/>{target}{}</p:cBhvr></p:animRot>",
                names(&["r"])
            )
        }
        "growShrink" => {
            let by = if option == "smaller" { 50_000 } else { 150_000 };
            format!(
                "<p:animScale><p:cBhvr><p:cTn id=\"0\" dur=\"{duration}\" fill=\"hold\"/>{target}</p:cBhvr><p:by x=\"{by}\" y=\"{by}\"/></p:animScale>"
            )
        }
        "transparency" => {
            let opacity = match option {
                "25" => "0.75",
                "75" => "0.25",
                _ => "0.5",
            };
            set("style.opacity", opacity, 0.0)
        }
        _ => format!(
            "<p:animMotion origin=\"layout\" path=\"M 0 0 L 0.25 0 E\" pathEditMode=\"relative\" ptsTypes=\"\"><p:cBhvr><p:cTn id=\"0\" dur=\"{duration}\" fill=\"hold\"/>{target}{}</p:cBhvr></p:animMotion>",
            names(&["ppt_x", "ppt_y"])
        ),
    }
}

/// Elements written with the `p` and `r` prefixes, copied into `doc`.
pub(super) fn build(doc: &mut XmlDoc, text: &str) -> Result<NodeId, PptxError> {
    let (p, a, r) = if xml::is_strict(doc) {
        (
            "http://purl.oclc.org/ooxml/presentationml/main",
            "http://purl.oclc.org/ooxml/drawingml/main",
            "http://purl.oclc.org/ooxml/officeDocument/relationships",
        )
    } else {
        (
            "http://schemas.openxmlformats.org/presentationml/2006/main",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        )
    };
    let wrapped = format!("<w xmlns:a=\"{a}\" xmlns:p=\"{p}\" xmlns:r=\"{r}\">{text}</w>");
    let from = XmlDoc::parse(wrapped.into_bytes().into(), &Limits::default())?;
    let node = from
        .children(from.root())
        .next()
        .ok_or(PptxError::BadPosition)?;
    Ok(doc.import(&from, node))
}

fn append(doc: &mut XmlDoc, parent: NodeId, node: NodeId) -> Result<(), PptxError> {
    let at = doc.children(parent).filter(|&c| c != node).count();
    Ok(doc.insert(parent, at, node)?)
}

fn move_last(doc: &mut XmlDoc, parent: NodeId, node: NodeId) -> Result<(), PptxError> {
    let at = doc.children(parent).filter(|&c| c != node).count();
    Ok(doc.move_to(node, parent, at)?)
}

fn set(doc: &mut XmlDoc, node: NodeId, name: &str, value: &str) -> Result<(), PptxError> {
    let plain = Name {
        namespace: None,
        prefix: "",
        local: name,
    };
    Ok(doc.set_attr(node, plain, value)?)
}

pub(super) fn under(doc: &XmlDoc, node: NodeId) -> Vec<NodeId> {
    let mut all = vec![node];
    let mut at = 0;
    while at < all.len() {
        let children: Vec<NodeId> = doc.children(all[at]).collect();
        all.extend(children);
        at += 1;
    }
    all
}

fn timing_of(doc: &XmlDoc) -> Option<NodeId> {
    xml::child(doc, doc.root(), "timing")
}

fn root_list(doc: &XmlDoc) -> Option<NodeId> {
    let par = xml::path(doc, timing_of(doc)?, &["tnLst", "par"])?;
    xml::path(doc, par, &["cTn", "childTnLst"])
}

/// The `childTnLst` of a `par` or `seq`.
fn list_of(doc: &XmlDoc, node: NodeId) -> Option<NodeId> {
    xml::path(doc, node, &["cTn", "childTnLst"])
}

fn pars(doc: &XmlDoc, node: NodeId) -> Vec<NodeId> {
    list_of(doc, node).map_or_else(Vec::new, |list| {
        doc.children(list)
            .filter(|&c| xml::local(doc, c) == "par")
            .collect()
    })
}

/// The sequences: the main one first, then each a shape's click runs, with
/// that shape.
fn sequences(doc: &XmlDoc) -> Vec<(NodeId, Option<u32>)> {
    let Some(list) = root_list(doc) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for seq in doc.children(list).filter(|&c| xml::local(doc, c) == "seq") {
        let Some(node) = xml::child(doc, seq, "cTn") else {
            continue;
        };
        match xml::attr(doc, node, "nodeType") {
            Some("mainSeq") => found.insert(0, (seq, None)),
            _ => {
                let shape = under(doc, seq)
                    .into_iter()
                    .filter(|&n| xml::local(doc, n) == "cond")
                    .find_map(|c| {
                        let target = xml::path(doc, c, &["tgtEl", "spTgt"])?;
                        xml::number(doc, target, "spid")
                    });
                if let Some(shape) = shape {
                    found.push((seq, Some(shape)));
                }
            }
        }
    }
    found
}

/// An effect and the wrappers that say when it starts.
#[derive(Clone, Copy)]
struct Placed {
    node: NodeId,
    click: NodeId,
    after: NodeId,
    start: EffectStart,
}

fn placed(doc: &XmlDoc, seq: NodeId) -> Vec<Placed> {
    let mut found = Vec::new();
    for click in pars(doc, seq) {
        for after in pars(doc, click) {
            for node in pars(doc, after) {
                let start = match xml::child(doc, node, "cTn")
                    .and_then(|c| xml::attr(doc, c, "nodeType"))
                {
                    Some("clickEffect") => EffectStart::OnClick,
                    Some("afterEffect") => EffectStart::AfterPrevious,
                    _ => EffectStart::WithPrevious,
                };
                found.push(Placed {
                    node,
                    click,
                    after,
                    start,
                });
            }
        }
    }
    found
}

fn shape_of(doc: &XmlDoc, effect: NodeId) -> Option<u32> {
    under(doc, effect)
        .into_iter()
        .find(|&n| xml::local(doc, n) == "spTgt")
        .and_then(|n| xml::number(doc, n, "spid"))
}

fn delay_of(doc: &XmlDoc, effect: NodeId) -> f64 {
    xml::child(doc, effect, "cTn")
        .and_then(|c| xml::path(doc, c, &["stCondLst", "cond"]))
        .and_then(|c| xml::number(doc, c, "delay"))
        .unwrap_or(0.0)
}

/// The time nodes under an effect's own, which say how long it runs.
fn inner_times(doc: &XmlDoc, effect: NodeId) -> Vec<NodeId> {
    let own = xml::child(doc, effect, "cTn");
    under(doc, effect)
        .into_iter()
        .filter(|&n| xml::local(doc, n) == "cTn" && Some(n) != own)
        .collect()
}

fn duration_of(doc: &XmlDoc, effect: NodeId) -> f64 {
    inner_times(doc, effect)
        .into_iter()
        .filter_map(|n| xml::number::<f64>(doc, n, "dur"))
        .fold(0.0, f64::max)
}

fn info(
    doc: &XmlDoc,
    effect: NodeId,
    start: EffectStart,
    trigger: Option<u32>,
) -> Option<EffectInfo> {
    let node = xml::child(doc, effect, "cTn")?;
    let class = match xml::attr(doc, node, "presetClass") {
        Some("entr") => EffectClass::Entrance,
        Some("exit") => EffectClass::Exit,
        Some("path") => EffectClass::Path,
        Some("mediacall") => EffectClass::Media,
        _ => EffectClass::Emphasis,
    };
    let id = xml::number(doc, node, "presetID").unwrap_or(0);
    let subtype: u32 = xml::number(doc, node, "presetSubtype").unwrap_or(0);
    let found = presets()
        .into_iter()
        .find(|p| p.class == class && p.id == id);
    let option = found.as_ref().and_then(|p| {
        p.options
            .iter()
            .find(|o| o.1 == subtype && !o.0.is_empty())
            .map(|o| o.0.to_owned())
    });
    let paragraphs = under(doc, effect)
        .into_iter()
        .find(|&n| xml::local(doc, n) == "pRg")
        .and_then(|n| Some((xml::number(doc, n, "st")?, xml::number(doc, n, "end")?)));
    let path = under(doc, effect)
        .into_iter()
        .find(|&n| xml::local(doc, n) == "animMotion")
        .and_then(|n| xml::attr(doc, n, "path").map(str::to_owned));
    Some(EffectInfo {
        shape: shape_of(doc, effect)?,
        paragraphs,
        trigger,
        start,
        class,
        preset: id,
        effect: found.map(|p| p.name.to_owned()),
        option,
        duration: duration_of(doc, effect),
        delay: delay_of(doc, effect),
        path,
    })
}

/// Every effect with its sequence, main sequence first.
fn effects_in(doc: &XmlDoc) -> Vec<(Placed, Option<u32>, EffectInfo)> {
    let mut found = Vec::new();
    for (seq, trigger) in sequences(doc) {
        for effect in placed(doc, seq) {
            if let Some(info) = info(doc, effect.node, effect.start, trigger) {
                found.push((effect, trigger, info));
            }
        }
    }
    found
}

/// The highest time node id in the timing.
fn last_id(doc: &XmlDoc) -> u32 {
    timing_of(doc).map_or(0, |t| {
        under(doc, t)
            .into_iter()
            .filter(|&n| xml::local(doc, n) == "cTn")
            .filter_map(|n| xml::number(doc, n, "id"))
            .max()
            .unwrap_or(0)
    })
}

/// Gives the time nodes under `node` whose id is 0, or all of them for a
/// copy, ids after the last.
fn number_ids(doc: &mut XmlDoc, node: NodeId, all: bool, next: &mut u32) -> Result<(), PptxError> {
    for n in under(doc, node) {
        if xml::local(doc, n) == "cTn" && (all || xml::attr(doc, n, "id") == Some("0")) {
            *next = next.saturating_add(1);
            set(doc, n, "id", &next.to_string())?;
        }
    }
    Ok(())
}

/// The main sequence, made with the timing around it where there is none.
fn main_sequence(doc: &mut XmlDoc) -> Result<NodeId, PptxError> {
    if let Some((seq, None)) = sequences(doc).first() {
        return Ok(*seq);
    }
    if root_list(doc).is_none() {
        if let Some(old) = timing_of(doc) {
            doc.remove(old)?;
        }
        let timing = build(
            doc,
            "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst/></p:cTn></p:par></p:tnLst></p:timing>",
        )?;
        let root = doc.root();
        let at = doc
            .children(root)
            .position(|c| xml::local(doc, c) == "extLst")
            .unwrap_or_else(|| doc.children(root).count());
        doc.insert(root, at, timing)?;
    }
    let list = root_list(doc).ok_or(PptxError::BadPosition)?;
    let seq = build(
        doc,
        "<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"0\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst/></p:cTn>\
         <p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>\
         <p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>",
    )?;
    doc.insert(list, 0, seq)?;
    let mut next = last_id(doc);
    number_ids(doc, seq, false, &mut next)?;
    Ok(seq)
}

/// Puts `condition` in place of the start conditions of a wrapper.
fn starting(doc: &mut XmlDoc, wrapper: NodeId, condition: &str) -> Result<(), PptxError> {
    let node = xml::child(doc, wrapper, "cTn").ok_or(PptxError::BadPosition)?;
    if let Some(old) = xml::child(doc, node, "stCondLst") {
        doc.remove(old)?;
    }
    let new = build(doc, &format!("<p:stCondLst>{condition}</p:stCondLst>"))?;
    Ok(doc.insert(node, 0, new)?)
}

fn wrapper(doc: &mut XmlDoc) -> Result<NodeId, PptxError> {
    build(
        doc,
        "<p:par><p:cTn id=\"0\" fill=\"hold\"><p:childTnLst/></p:cTn></p:par>",
    )
}

/// Rebuilds the main sequence so that its effects stand in the order and with
/// the starts of `order`. A wrapper whose first effect still leads its group is
/// kept with all it holds.
fn regroup(
    doc: &mut XmlDoc,
    seq: NodeId,
    was: &[Placed],
    order: &[(NodeId, EffectStart)],
) -> Result<(), PptxError> {
    let mut groups: Vec<Vec<Vec<(NodeId, EffectStart)>>> = Vec::new();
    for &(node, start) in order {
        if groups.is_empty() || start == EffectStart::OnClick {
            groups.push(vec![Vec::new()]);
        } else if start == EffectStart::AfterPrevious {
            if let Some(group) = groups.last_mut() {
                group.push(Vec::new());
            }
        }
        if let Some(sub) = groups.last_mut().and_then(|g| g.last_mut()) {
            sub.push((node, start));
        }
    }
    // The first effect of each old wrapper.
    let mut led_click = HashMap::new();
    let mut led_after = HashMap::new();
    for effect in was.iter().rev() {
        led_click.insert(effect.click, effect.node);
        led_after.insert(effect.after, effect.node);
    }
    let keep = |led: &HashMap<NodeId, NodeId>, first: NodeId| {
        led.iter().find(|&(_, &n)| n == first).map(|(&w, _)| w)
    };
    let old_click: HashSet<NodeId> = was.iter().map(|e| e.click).collect();
    let old_after: HashSet<NodeId> = was.iter().map(|e| e.after).collect();
    let mut used = HashSet::new();
    let sequence_id = xml::child(doc, seq, "cTn")
        .and_then(|c| xml::attr(doc, c, "id"))
        .unwrap_or("2")
        .to_owned();
    let list = list_of(doc, seq).ok_or(PptxError::BadPosition)?;
    let mut next = last_id(doc);
    for (number, group) in groups.iter().enumerate() {
        let Some(&(lead, start)) = group.first().and_then(|g| g.first()) else {
            continue;
        };
        let click = match keep(&led_click, lead).filter(|w| !used.contains(w)) {
            Some(found) => found,
            None => wrapper(doc)?,
        };
        used.insert(click);
        let mut condition = "<p:cond delay=\"indefinite\"/>".to_owned();
        // Effects before any click start with the slide.
        if number == 0 && start != EffectStart::OnClick {
            condition.push_str(&format!(
                "<p:cond evt=\"onBegin\" delay=\"0\"><p:tn val=\"{sequence_id}\"/></p:cond>"
            ));
        }
        starting(doc, click, &condition)?;
        if doc.children(list).any(|c| c == click) {
            move_last(doc, list, click)?;
        } else {
            append(doc, list, click)?;
        }
        let inner = list_of(doc, click).ok_or(PptxError::BadPosition)?;
        let mut time = 0.0;
        for sub in group {
            let Some(&(lead, _)) = sub.first() else {
                continue;
            };
            let after = match keep(&led_after, lead).filter(|w| !used.contains(w)) {
                Some(found) => found,
                None => wrapper(doc)?,
            };
            used.insert(after);
            starting(doc, after, &format!("<p:cond delay=\"{time}\"/>"))?;
            if old_after.contains(&after) || doc.children(inner).any(|c| c == after) {
                move_last(doc, inner, after)?;
            } else {
                append(doc, inner, after)?;
            }
            let effects = list_of(doc, after).ok_or(PptxError::BadPosition)?;
            let mut end = 0.0_f64;
            for &(node, start) in sub {
                let own = xml::child(doc, node, "cTn").ok_or(PptxError::BadPosition)?;
                set(doc, own, "nodeType", node_type(start))?;
                end = end.max(delay_of(doc, node) + duration_of(doc, node));
                move_last(doc, effects, node)?;
            }
            time += end;
            number_ids(doc, after, false, &mut next)?;
        }
        number_ids(doc, click, false, &mut next)?;
    }
    for wrapper in old_after.iter().chain(&old_click) {
        if !used.contains(wrapper) {
            doc.remove(*wrapper)?;
        }
    }
    Ok(())
}

/// Takes away what holds no effect any more, and the build entries of shapes
/// with none.
fn tidy(doc: &mut XmlDoc) -> Result<(), PptxError> {
    for (seq, _) in sequences(doc) {
        if placed(doc, seq).is_empty() {
            doc.remove(seq)?;
        }
    }
    let Some(timing) = timing_of(doc) else {
        return Ok(());
    };
    let animated: BTreeSet<u32> = effects_in(doc).iter().map(|e| e.2.shape).collect();
    if let Some(builds) = xml::child(doc, timing, "bldLst") {
        let gone: Vec<NodeId> = doc
            .children(builds)
            .filter(|&b| xml::number(doc, b, "spid").is_some_and(|id: u32| !animated.contains(&id)))
            .collect();
        for build in gone {
            doc.remove(build)?;
        }
        if doc.children(builds).next().is_none() {
            doc.remove(builds)?;
        }
    }
    if root_list(doc).is_some_and(|list| doc.children(list).next().is_none()) {
        doc.remove(timing)?;
    }
    Ok(())
}

/// Lists a shape with text in the build list, which PowerPoint needs to animate
/// it (19.5.14).
fn built(doc: &mut XmlDoc, shape: u32, by_paragraph: bool) -> Result<(), PptxError> {
    let has_text = shapes::tree(doc).is_some_and(|tree| {
        under(doc, tree).into_iter().any(|n| {
            xml::local(doc, n) == "sp"
                && under(doc, n).iter().any(|&c| {
                    xml::local(doc, c) == "cNvPr" && xml::number(doc, c, "id") == Some(shape)
                })
                && xml::child(doc, n, "txBody").is_some()
        })
    });
    let Some(timing) = timing_of(doc).filter(|_| has_text) else {
        return Ok(());
    };
    let builds = match xml::child(doc, timing, "bldLst") {
        Some(found) => found,
        None => {
            let new = build(doc, "<p:bldLst/>")?;
            let at = doc
                .children(timing)
                .position(|c| xml::local(doc, c) == "extLst");
            let at = at.unwrap_or_else(|| doc.children(timing).count());
            doc.insert(timing, at, new)?;
            new
        }
    };
    let listed = doc
        .children(builds)
        .find(|&b| xml::number(doc, b, "spid") == Some(shape));
    let entry = match listed {
        Some(found) => found,
        None => {
            let new = build(doc, &format!("<p:bldP spid=\"{shape}\" grpId=\"0\"/>"))?;
            append(doc, builds, new)?;
            new
        }
    };
    if by_paragraph {
        set(doc, entry, "build", "p")?;
    }
    Ok(())
}

/// The paragraphs of the shape that hold text, by their places.
fn written_paragraphs(doc: &XmlDoc, shape: u32) -> Vec<u32> {
    let Some(body) = shapes::tree(doc)
        .and_then(|tree| shapes::find(doc, tree, shape))
        .and_then(|(found, _)| xml::child(doc, found.node, "txBody"))
    else {
        return Vec::new();
    };
    doc.children(body)
        .filter(|&c| xml::local(doc, c) == "p")
        .zip(0..)
        .filter(|&(p, _)| {
            under(doc, p)
                .into_iter()
                .any(|n| xml::local(doc, n) == "t" && !doc.text(n).is_empty())
        })
        .map(|(_, place)| place)
        .collect()
}

/// The place in the timing's root list after its sequences and before its
/// media nodes.
fn after_sequences(doc: &XmlDoc, list: NodeId) -> usize {
    doc.children(list)
        .position(|c| xml::local(doc, c) != "seq")
        .unwrap_or_else(|| doc.children(list).count())
}

/// The main sequence, or the one a click of `trigger` runs, made where there
/// is none.
fn sequence_of(doc: &mut XmlDoc, trigger: Option<u32>) -> Result<NodeId, PptxError> {
    let Some(shape) = trigger else {
        return main_sequence(doc);
    };
    if let Some((seq, _)) = sequences(doc).into_iter().find(|s| s.1 == Some(shape)) {
        return Ok(seq);
    }
    let click = format!(
        "<p:cond evt=\"onClick\" delay=\"0\"><p:tgtEl><p:spTgt spid=\"{shape}\"/></p:tgtEl></p:cond>"
    );
    let seq = build(
        doc,
        &format!(
            "<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"0\" restart=\"whenNotActive\" fill=\"hold\" evtFilter=\"cancelBubble\" nodeType=\"interactiveSeq\">\
             <p:stCondLst>{click}</p:stCondLst><p:endSync evt=\"end\" delay=\"0\"><p:rtn val=\"all\"/></p:endSync><p:childTnLst/></p:cTn>\
             <p:nextCondLst>{click}</p:nextCondLst></p:seq>"
        ),
    )?;
    let list = root_list(doc).ok_or(PptxError::BadPosition)?;
    doc.insert(list, after_sequences(doc, list), seq)?;
    let mut next = last_id(doc);
    number_ids(doc, seq, false, &mut next)?;
    Ok(seq)
}

/// Where `node` stands in its sequence's order.
fn position(order: &[(NodeId, EffectStart)], node: NodeId) -> Result<usize, PptxError> {
    order
        .iter()
        .position(|e| e.0 == node)
        .ok_or(PptxError::BadPosition)
}

fn effect_count(found: usize, asked: usize) -> Result<(), PptxError> {
    if asked < found {
        Ok(())
    } else {
        Err(PptxError::BadValue(format!("there is no effect {asked}")))
    }
}

fn time_value(ms: f64) -> Result<f64, PptxError> {
    // The schema holds times as unsigned 32 bit numbers.
    if ms.is_finite() && (0.0..=f64::from(u32::MAX)).contains(&ms) {
        Ok(ms.round())
    } else {
        Err(PptxError::BadValue(format!("{ms} is no time")))
    }
}

/// The main sequence as it is to be rebuilt.
fn main_order(doc: &XmlDoc, seq: NodeId) -> (Vec<Placed>, Vec<(NodeId, EffectStart)>) {
    let was = placed(doc, seq);
    let order = was.iter().map(|e| (e.node, e.start)).collect();
    (was, order)
}

/// Changes the slide's animations, each of the two forms where the file
/// holds them twice.
fn change_timing(doc: &mut XmlDoc, shapes_here: &[u32], op: &TimingOp) -> Result<(), PptxError> {
    if !wrapped::held_twice(doc) {
        return change_effects(doc, shapes_here, op);
    }
    wrapped::change(
        doc,
        |newer| change_effects(newer, shapes_here, op),
        |plain, newer| match counterpart(op, newer, plain) {
            Some(op) => change_effects(plain, shapes_here, &op),
            None => Ok(()),
        },
    )
}

/// `op`, which counts the effects of `newer`, as it counts those of `plain`:
/// an effect of one is that of the other with the same time node id. `None`
/// where `plain` lacks it.
fn counterpart(op: &TimingOp, newer: &XmlDoc, plain: &XmlDoc) -> Option<TimingOp> {
    let id = |doc: &XmlDoc, node: NodeId| {
        xml::child(doc, node, "cTn").and_then(|c| xml::number::<u32>(doc, c, "id"))
    };
    let (from, to) = (effects_in(newer), effects_in(plain));
    let there = |effect: usize| {
        let wanted = id(newer, from.get(effect)?.0.node)?;
        to.iter().position(|e| id(plain, e.0.node) == Some(wanted))
    };
    let mut op = op.clone();
    match &mut op {
        TimingOp::SetTrigger { effect, .. }
        | TimingOp::RemoveEffect { effect }
        | TimingOp::SetStart { effect, .. }
        | TimingOp::SetDuration { effect, .. }
        | TimingOp::SetDelay { effect, .. }
        | TimingOp::SetOption { effect, .. }
        | TimingOp::SetPath { effect, .. } => *effect = there(*effect)?,
        TimingOp::ReorderEffect { effect, to } => {
            *effect = there(*effect)?;
            *to = there(*to)?;
        }
        TimingOp::AddEffect { .. }
        | TimingOp::Paint { .. }
        | TimingOp::SetTransition { .. }
        | TimingOp::ApplyToAll => {}
    }
    Some(op)
}

/// How many paragraphs of text the shape numbered `shape` holds.
fn paragraphs_of(doc: &XmlDoc, shape: u32) -> usize {
    shapes::tree(doc)
        .and_then(|tree| shapes::find_shown(doc, tree, shape))
        .and_then(|(holder, _)| xml::child(doc, holder, "txBody"))
        .map_or(0, |body| {
            doc.children(body)
                .filter(|&c| xml::local(doc, c) == "p")
                .count()
        })
}

fn change_effects(doc: &mut XmlDoc, shapes_here: &[u32], op: &TimingOp) -> Result<(), PptxError> {
    let listed = effects_in(doc);
    let at = |effect: usize| -> Result<(Placed, Option<u32>, EffectInfo), PptxError> {
        effect_count(listed.len(), effect)?;
        Ok(listed[effect].clone())
    };
    let known = |shape: u32| {
        if shapes_here.contains(&shape) {
            Ok(())
        } else {
            Err(PptxError::NoShape(shape))
        }
    };
    let seq = main_sequence(doc)?;
    let (was, mut order) = main_order(doc, seq);
    match op {
        TimingOp::AddEffect {
            shape,
            class,
            effect,
            option,
            start,
            by_paragraph,
        } => {
            known(*shape)?;
            let preset = presets()
                .into_iter()
                .find(|p| p.class == *class && p.name == effect)
                .ok_or_else(|| PptxError::BadValue(format!("no effect {effect} of that class")))?;
            let option = option.as_deref().unwrap_or(preset.options[0].0);
            let subtype = preset
                .options
                .iter()
                .find(|o| o.0 == option)
                .ok_or_else(|| PptxError::BadValue(format!("{effect} has no option {option}")))?
                .1;
            let targets: Vec<Option<u32>> = if *by_paragraph {
                written_paragraphs(doc, *shape)
                    .into_iter()
                    .map(Some)
                    .collect()
            } else {
                vec![None]
            };
            if targets.is_empty() {
                return Err(PptxError::BadValue("the shape has no text".to_owned()));
            }
            let mut next = last_id(doc);
            for (index, paragraph) in targets.into_iter().enumerate() {
                let start = if index == 0 {
                    *start
                } else {
                    EffectStart::OnClick
                };
                let text = format!(
                    "<p:par><p:cTn id=\"0\" presetID=\"{}\" presetClass=\"{}\" presetSubtype=\"{subtype}\" fill=\"hold\" grpId=\"0\" nodeType=\"{}\">\
                     <p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{}</p:childTnLst></p:cTn></p:par>",
                    preset.id,
                    class_name(*class),
                    node_type(start),
                    behaviours(&preset, option, *shape, paragraph, f64::from(preset.duration)),
                );
                let node = build(doc, &text)?;
                number_ids(doc, node, false, &mut next)?;
                // It waits in the sequence until it is put in its group.
                append(doc, list_of(doc, seq).ok_or(PptxError::BadPosition)?, node)?;
                order.push((node, start));
            }
            regroup(doc, seq, &was, &order)?;
            built(doc, *shape, *by_paragraph)?;
        }
        TimingOp::SetTrigger { effect, trigger } => {
            let (found, from, _) = at(*effect)?;
            if let Some(trigger) = trigger {
                known(*trigger)?;
            }
            if from == *trigger {
                return Ok(());
            }
            let source = sequence_of(doc, from)?;
            let (was, mut order) = main_order(doc, source);
            order.retain(|e| e.0 != found.node);
            doc.remove(found.node)?;
            regroup(doc, source, &was, &order)?;
            let target = sequence_of(doc, *trigger)?;
            let (was, mut order) = main_order(doc, target);
            // What a shape's click runs first waits for that click.
            let start = match trigger {
                Some(_) if order.is_empty() => EffectStart::OnClick,
                _ => found.start,
            };
            append(
                doc,
                list_of(doc, target).ok_or(PptxError::BadPosition)?,
                found.node,
            )?;
            order.push((found.node, start));
            regroup(doc, target, &was, &order)?;
        }
        // An index counts the listed effects, so the sequence and the place
        // in it come from the effect's node.
        TimingOp::RemoveEffect { effect } => {
            let (found, from, _) = at(*effect)?;
            let own = sequence_of(doc, from)?;
            let (was, mut order) = main_order(doc, own);
            doc.remove(found.node)?;
            // It stays in `was`, so that a wrapper it leaves empty is removed.
            order.retain(|e| e.0 != found.node);
            regroup(doc, own, &was, &order)?;
            // A trigger with nothing left to run would still take clicks.
            if from.is_some() && order.is_empty() {
                doc.remove(own)?;
            }
        }
        TimingOp::ReorderEffect { effect, to } => {
            let (found, from, _) = at(*effect)?;
            let (target, target_from, _) = at(*to)?;
            if from != target_from {
                return Err(PptxError::Unsupported(
                    "an effect moves only among those of its own trigger".to_owned(),
                ));
            }
            let own = sequence_of(doc, from)?;
            let (was, mut order) = main_order(doc, own);
            let to = position(&order, target.node)?;
            let moved = order.remove(position(&order, found.node)?);
            order.insert(to, moved);
            regroup(doc, own, &was, &order)?;
        }
        TimingOp::SetStart { effect, start } => {
            let (found, from, _) = at(*effect)?;
            let own = sequence_of(doc, from)?;
            let (was, mut order) = main_order(doc, own);
            let place = position(&order, found.node)?;
            order[place].1 = *start;
            regroup(doc, own, &was, &order)?;
        }
        TimingOp::SetDuration { effect, ms } => {
            let (found, from, info) = at(*effect)?;
            let own = sequence_of(doc, from)?;
            let (was, order) = main_order(doc, own);
            let ms = time_value(*ms)?.max(1.0);
            let mut changed = false;
            for node in inner_times(doc, found.node) {
                match xml::number::<f64>(doc, node, "dur") {
                    // A one millisecond node sets a value at its delay: an
                    // exit's hides the shape as it ends.
                    Some(d) if d <= 1.0 => {
                        let cond = xml::path(doc, node, &["stCondLst", "cond"]);
                        if let Some(cond) = cond.filter(|&c| {
                            xml::number::<f64>(doc, c, "delay").is_some_and(|d| d > 0.0)
                        }) {
                            set(doc, cond, "delay", &(ms - 1.0).to_string())?;
                        }
                    }
                    Some(_) => {
                        set(doc, node, "dur", &ms.to_string())?;
                        changed = true;
                    }
                    None => {}
                }
            }
            if !changed {
                return Err(PptxError::Unsupported(format!(
                    "effect {} has no duration",
                    info.preset
                )));
            }
            regroup(doc, own, &was, &order)?;
        }
        TimingOp::SetDelay { effect, ms } => {
            let (found, from, _) = at(*effect)?;
            let own = sequence_of(doc, from)?;
            let (was, order) = main_order(doc, own);
            let ms = time_value(*ms)?;
            starting(doc, found.node, &format!("<p:cond delay=\"{ms}\"/>"))?;
            regroup(doc, own, &was, &order)?;
        }
        TimingOp::SetOption { effect, option } => {
            let (found, _, info) = at(*effect)?;
            let preset = presets()
                .into_iter()
                .find(|p| p.class == info.class && p.id == info.preset)
                .ok_or_else(|| {
                    PptxError::Unsupported(
                        "the options of an effect Kern does not write".to_owned(),
                    )
                })?;
            let subtype = preset
                .options
                .iter()
                .find(|o| o.0 == option)
                .ok_or_else(|| PptxError::BadValue(format!("no option {option}")))?
                .1;
            let node = xml::child(doc, found.node, "cTn").ok_or(PptxError::BadPosition)?;
            // What the behaviours act on (a range of paragraphs or letters,
            // one series of a chart) is not what the option changes.
            let before = doc.clone();
            let target = under(&before, node)
                .into_iter()
                .find(|&n| xml::local(&before, n) == "tgtEl");
            if let Some(old) = xml::child(doc, node, "childTnLst") {
                doc.remove(old)?;
            }
            let duration = if info.duration > 1.0 {
                info.duration
            } else {
                f64::from(preset.duration)
            };
            let new = build(
                doc,
                &format!(
                    "<p:childTnLst>{}</p:childTnLst>",
                    behaviours(
                        &preset,
                        option,
                        info.shape,
                        info.paragraphs.map(|(first, _)| first),
                        duration
                    )
                ),
            )?;
            if let Some(target) = target {
                let made: Vec<NodeId> = under(doc, new)
                    .into_iter()
                    .filter(|&n| xml::local(doc, n) == "tgtEl")
                    .collect();
                for old in made {
                    let holder = under(doc, new)
                        .into_iter()
                        .find(|&n| doc.children(n).any(|c| c == old));
                    let Some(holder) = holder else {
                        continue;
                    };
                    let at = doc.children(holder).take_while(|&c| c != old).count();
                    let copy = doc.import(&before, target);
                    doc.insert(holder, at, copy)?;
                    doc.remove(old)?;
                }
            }
            let mut next = last_id(doc);
            number_ids(doc, new, false, &mut next)?;
            append(doc, node, new)?;
            set(doc, node, "presetSubtype", &subtype.to_string())?;
            regroup(doc, seq, &was, &order)?;
        }
        TimingOp::SetPath { effect, path } => {
            let (found, _, _) = at(*effect)?;
            let motion = under(doc, found.node)
                .into_iter()
                .find(|&n| xml::local(doc, n) == "animMotion")
                .ok_or_else(|| PptxError::BadValue("the effect moves along no path".to_owned()))?;
            set(doc, motion, "path", path)?;
        }
        TimingOp::Paint { from, to } => {
            known(*from)?;
            let source = doc.clone();
            let copied: Vec<(NodeId, EffectStart)> = order
                .iter()
                .copied()
                .filter(|e| shape_of(&source, e.0) == Some(*from))
                .collect();
            if copied.is_empty() {
                return Err(PptxError::BadValue(
                    "the shape has no effects to copy".to_owned(),
                ));
            }
            let mut next = last_id(doc);
            for &shape in to {
                known(shape)?;
                if shape == *from {
                    continue;
                }
                let own: Vec<NodeId> = order
                    .iter()
                    .map(|e| e.0)
                    .filter(|&n| shape_of(doc, n) == Some(shape))
                    .collect();
                for node in &own {
                    doc.remove(*node)?;
                }
                order.retain(|e| !own.contains(&e.0));
                let paragraphs = paragraphs_of(doc, shape);
                for &(node, start) in &copied {
                    // An effect on words the shape does not have stays
                    // behind: a target that is not there spoils the file.
                    let lacking = under(&source, node).into_iter().any(|n| {
                        xml::local(&source, n) == "txEl" && paragraphs == 0
                            || xml::local(&source, n) == "pRg"
                                && xml::number(&source, n, "st")
                                    .is_some_and(|st: usize| st >= paragraphs)
                    });
                    if lacking {
                        continue;
                    }
                    let copy = doc.import(&source, node);
                    for target in under(doc, copy) {
                        match xml::local(doc, target) {
                            "spTgt" => set(doc, target, "spid", &shape.to_string())?,
                            "pRg"
                                if xml::number(doc, target, "end")
                                    .is_some_and(|end: usize| end >= paragraphs) =>
                            {
                                set(doc, target, "end", &(paragraphs - 1).to_string())?;
                            }
                            _ => {}
                        }
                    }
                    number_ids(doc, copy, true, &mut next)?;
                    append(doc, list_of(doc, seq).ok_or(PptxError::BadPosition)?, copy)?;
                    order.push((copy, start));
                }
                built(doc, shape, false)?;
            }
            regroup(doc, seq, &was, &order)?;
        }
        TimingOp::SetTransition { .. } | TimingOp::ApplyToAll => {}
    }
    tidy(doc)
}

/// The effect that plays `shape` when its turn comes.
fn play_effect(shape: u32, start: EffectStart) -> String {
    format!(
        "<p:par><p:cTn id=\"0\" presetID=\"1\" presetClass=\"mediacall\" presetSubtype=\"0\" fill=\"hold\" nodeType=\"{}\">\
         <p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst><p:cmd type=\"call\" cmd=\"playFrom(0.0)\">\
         <p:cBhvr><p:cTn id=\"0\" dur=\"1\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"{shape}\"/></p:tgtEl></p:cBhvr></p:cmd>\
         </p:childTnLst></p:cTn></p:par>",
        node_type(start)
    )
}

/// The media node of `shape`, which holds its volume and the like, made where
/// there is none.
fn media_node(doc: &mut XmlDoc, shape: u32, video: bool) -> Result<(NodeId, NodeId), PptxError> {
    if let Some(found) = clips::node(doc, shape) {
        return Ok(found);
    }
    // The tree and its list are made with the main sequence.
    main_sequence(doc)?;
    let list = root_list(doc).ok_or(PptxError::BadPosition)?;
    let tag = if video { "video" } else { "audio" };
    let stop = if video {
        ""
    } else {
        "<p:endCondLst><p:cond evt=\"onStopAudio\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:endCondLst>"
    };
    let outer = build(
        doc,
        &format!(
            "<p:{tag}><p:cMediaNode vol=\"80000\"><p:cTn id=\"0\" fill=\"hold\" display=\"0\">\
             <p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst>{stop}</p:cTn>\
             <p:tgtEl><p:spTgt spid=\"{shape}\"/></p:tgtEl></p:cMediaNode></p:{tag}>"
        ),
    )?;
    append(doc, list, outer)?;
    let mut next = last_id(doc);
    number_ids(doc, outer, false, &mut next)?;
    clips::node(doc, shape).ok_or(PptxError::BadPosition)
}

/// Makes `shape` start as `start` says, in place of how it started.
fn start_media(doc: &mut XmlDoc, shape: u32, start: ClipStart) -> Result<(), PptxError> {
    let old: Vec<NodeId> = effects_in(doc)
        .into_iter()
        .filter(|e| e.2.shape == shape && e.2.class == EffectClass::Media)
        .filter(|e| {
            under(doc, e.0.node).into_iter().any(|n| {
                xml::local(doc, n) == "cmd"
                    && xml::attr(doc, n, "cmd").is_some_and(|c| c.starts_with("playFrom"))
            })
        })
        .map(|e| e.0.node)
        .collect();
    let seq = main_sequence(doc)?;
    let (was, mut order) = main_order(doc, seq);
    for node in &old {
        doc.remove(*node)?;
    }
    order.retain(|e| !old.contains(&e.0));
    let mut next = last_id(doc);
    match start {
        ClipStart::WhenClicked => {
            let text = format!(
                "<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"0\" restart=\"whenNotActive\" fill=\"hold\" evtFilter=\"cancelBubble\" nodeType=\"interactiveSeq\">\
                 <p:stCondLst><p:cond evt=\"onClick\" delay=\"0\"><p:tgtEl><p:spTgt spid=\"{shape}\"/></p:tgtEl></p:cond></p:stCondLst>\
                 <p:endSync evt=\"end\" delay=\"0\"><p:rtn val=\"all\"/></p:endSync><p:childTnLst>\
                 <p:par><p:cTn id=\"0\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
                 <p:par><p:cTn id=\"0\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{}</p:childTnLst></p:cTn></p:par>\
                 </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn>\
                 <p:nextCondLst><p:cond evt=\"onClick\" delay=\"0\"><p:tgtEl><p:spTgt spid=\"{shape}\"/></p:tgtEl></p:cond></p:nextCondLst></p:seq>",
                play_effect(shape, EffectStart::OnClick)
            );
            let node = build(doc, &text)?;
            number_ids(doc, node, false, &mut next)?;
            let list = root_list(doc).ok_or(PptxError::BadPosition)?;
            let at = after_sequences(doc, list);
            doc.insert(list, at, node)?;
            regroup(doc, seq, &was, &order)?;
        }
        ClipStart::InClickSequence | ClipStart::Automatically => {
            let start = if start == ClipStart::Automatically {
                EffectStart::AfterPrevious
            } else {
                EffectStart::OnClick
            };
            let node = build(doc, &play_effect(shape, start))?;
            number_ids(doc, node, false, &mut next)?;
            append(doc, list_of(doc, seq).ok_or(PptxError::BadPosition)?, node)?;
            // Media played with the slide comes first.
            if start == EffectStart::OnClick {
                order.push((node, start));
            } else {
                order.insert(0, (node, start));
            }
            regroup(doc, seq, &was, &order)?;
        }
    }
    tidy(doc)
}

/// Writes the trim and fade of a clip into its `p14:media`.
fn write_cut(doc: &mut XmlDoc, shape: u32, change: &MediaChange) -> Result<(), PptxError> {
    if change.trim.is_none() && change.fade.is_none() {
        return Ok(());
    }
    let picture = clips::pictures(doc)
        .into_iter()
        .find(|p| p.shape == shape)
        .ok_or(PptxError::NoShape(shape))?;
    let media = under(doc, picture.settings)
        .into_iter()
        .find(|&n| xml::local(doc, n) == "media")
        .ok_or_else(|| {
            PptxError::Unsupported("a clip with no p14:media cannot be trimmed".to_owned())
        })?;
    let both = |pair: (f64, f64)| -> Result<(f64, f64), PptxError> {
        Ok((time_value(pair.0)?, time_value(pair.1)?))
    };
    for (name, names, pair, at) in [
        ("trim", ["st", "end"], change.trim, 0),
        ("fade", ["in", "out"], change.fade, 1),
    ] {
        let Some(pair) = pair else {
            continue;
        };
        let (first, second) = both(pair)?;
        let found = doc.children(media).find(|&c| xml::local(doc, c) == name);
        if let Some(old) = found {
            doc.remove(old)?;
        }
        if first == 0.0 && second == 0.0 {
            continue;
        }
        let new = build(
            doc,
            &format!(
                "<p14:{name} xmlns:p14=\"{P14}\" {}=\"{first}\" {}=\"{second}\"/>",
                names[0], names[1]
            ),
        )?;
        let has_trim = doc.children(media).any(|c| xml::local(doc, c) == "trim");
        doc.insert(media, if has_trim { at } else { 0 }, new)?;
    }
    Ok(())
}

/// Changes how the clip of `shape` plays; the poster is the caller's.
pub(super) fn change_media(
    doc: &mut XmlDoc,
    shape: u32,
    change: &MediaChange,
) -> Result<(), PptxError> {
    let video = clips::pictures(doc)
        .into_iter()
        .find(|p| p.shape == shape)
        .map(|p| p.kind == ClipKind::Video)
        .ok_or(PptxError::NoShape(shape))?;
    write_cut(doc, shape, change)?;
    if let Some(start) = change.start {
        start_media(doc, shape, start)?;
    }
    let (outer, node) = media_node(doc, shape, video)?;
    if let Some(volume) = change.volume {
        if !(0.0..=1.0).contains(&volume) {
            return Err(PptxError::BadValue(format!("{volume} is no volume")));
        }
        set(doc, node, "vol", &(volume * 100_000.0).round().to_string())?;
    }
    if let Some(mute) = change.mute {
        set(doc, node, "mute", if mute { "1" } else { "0" })?;
    }
    if let Some(slides) = change.across_slides {
        set(doc, node, "numSld", &slides.max(1).to_string())?;
    }
    if let Some(hide) = change.hide_when_stopped {
        set(doc, node, "showWhenStopped", if hide { "0" } else { "1" })?;
    }
    if let Some(looping) = change.looping {
        let time = xml::child(doc, node, "cTn").ok_or(PptxError::BadPosition)?;
        if looping {
            set(doc, time, "repeatCount", "indefinite")?;
        } else {
            doc.remove_attr(time, None, "repeatCount");
        }
    }
    if let Some(full) = change.full_screen {
        if !video {
            return Err(PptxError::BadValue("audio has no full screen".to_owned()));
        }
        set(doc, outer, "fullScrn", if full { "1" } else { "0" })?;
    }
    Ok(())
}

const P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const P15: &str = "http://schemas.microsoft.com/office/powerpoint/2012/main";
const P159: &str = "http://schemas.microsoft.com/office/powerpoint/2015/09/main";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// The prefix and namespace a kind's element is written with, where not
/// PresentationML's.
fn extension(kind: TransitionKind) -> Option<(&'static str, &'static str)> {
    use TransitionKind as K;
    match kind {
        K::Vortex
        | K::Switch
        | K::Flip
        | K::Ripple
        | K::Glitter
        | K::Honeycomb
        | K::Flash
        | K::Ferris
        | K::Gallery
        | K::Conveyor
        | K::Pan
        | K::Doors
        | K::Window
        | K::Warp
        | K::Reveal
        | K::Shred
        | K::FlyThrough
        | K::Prism
        | K::WheelReverse => Some(("p14", P14)),
        K::FallOver
        | K::Drape
        | K::Curtains
        | K::Wind
        | K::Prestige
        | K::Fracture
        | K::Crush
        | K::PeelOff
        | K::PageCurlSingle
        | K::PageCurlDouble
        | K::Airplane
        | K::Origami => Some(("p15", P15)),
        K::Morph => Some(("p159", P159)),
        _ => None,
    }
}

fn kind_named(name: &str) -> Result<TransitionKind, PptxError> {
    if name == "none" {
        return Ok(TransitionKind::None);
    }
    TransitionKind::all()
        .find(|k| k.name() == name)
        .ok_or_else(|| PptxError::BadValue(format!("no transition {name}")))
}

/// The `p:transition` of a slide, or the `mc:AlternateContent` holding it.
/// Relates `part` to each sound a transition copied from another slide
/// names: a relationship id means nothing outside the part that has it.
fn carry_sounds(part: &mut Part, from: &[Relationship], copy: NodeId) -> Result<(), PptxError> {
    for node in under(&part.doc, copy) {
        for namespace in xml::RELATIONSHIPS {
            let Some(id) = part.doc.attr(node, Some(namespace), "embed") else {
                continue;
            };
            let Some(found) = from.iter().find(|r| r.id == id) else {
                continue;
            };
            let id = relate(part, found.kind.clone(), found.target.clone());
            let embed = Name {
                namespace: Some(namespace),
                prefix: "r",
                local: "embed",
            };
            part.doc.set_attr(node, embed, &id)?;
        }
    }
    Ok(())
}

fn transition_node(doc: &XmlDoc) -> Option<NodeId> {
    doc.children(doc.root()).find(|&c| {
        xml::local(doc, c) == "transition"
            || (xml::local(doc, c) == "AlternateContent"
                && under(doc, c)
                    .into_iter()
                    .any(|n| xml::local(doc, n) == "transition"))
    })
}

/// Puts `node` where a transition stands: after `cSld` and the colour map.
fn place_transition(doc: &mut XmlDoc, node: NodeId) -> Result<(), PptxError> {
    if let Some(old) = transition_node(doc) {
        doc.remove(old)?;
    }
    let root = doc.root();
    let at = doc
        .children(root)
        .position(|c| xml::local(doc, c) == "extLst" || wrapped::timings(doc).contains(&c))
        .unwrap_or_else(|| doc.children(root).count());
    Ok(doc.insert(root, at, node)?)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// Writes `change` over the transition of a slide, keeping its sound.
fn write_transition(
    doc: &mut XmlDoc,
    was: &Transition,
    change: &TransitionChange,
) -> Result<(), PptxError> {
    let kind = match &change.kind {
        Some(name) => kind_named(name)?,
        None => was.kind,
    };
    if kind == TransitionKind::Unknown {
        return Err(PptxError::Unsupported(
            "a transition Kern does not know is left as it is".to_owned(),
        ));
    }
    let direction = change.direction.clone().unwrap_or_else(|| {
        if kind == was.kind {
            was.direction.clone()
        } else {
            String::new()
        }
    });
    // A slide with no transition has no duration to keep, and one of no
    // length never plays: a new one takes what `spd` defaults to.
    let kept = if was.kind == TransitionKind::None && kind != TransitionKind::None {
        FAST
    } else {
        was.duration
    };
    let duration = time_value(change.duration.unwrap_or(kept))?;
    let on_click = change.on_click.unwrap_or(was.on_click);
    let after = match change.after {
        Some(Some(ms)) => Some(time_value(ms)?),
        Some(None) => None,
        None => was.after,
    };
    // The sound and the old kind's element, to keep what they hold.
    let old = transition_node(doc).and_then(|n| {
        under(doc, n)
            .into_iter()
            .find(|&c| xml::local(doc, c) == "transition")
    });
    let sound = old.and_then(|t| xml::child(doc, t, "sndAc"));
    let element = old.filter(|_| kind == was.kind).and_then(|t| {
        doc.children(t)
            .find(|&c| !matches!(xml::local(doc, c), "sndAc" | "extLst"))
    });
    if kind == TransitionKind::None && on_click && after.is_none() && sound.is_none() {
        if let Some(found) = transition_node(doc) {
            doc.remove(found)?;
        }
        return Ok(());
    }
    let speed = if duration <= 500.0 {
        "fast"
    } else if duration <= 750.0 {
        "med"
    } else {
        "slow"
    };
    let mut attributes = format!(" spd=\"{speed}\"");
    if !on_click {
        attributes.push_str(" advClick=\"0\"");
    }
    if let Some(after) = after {
        attributes.push_str(&format!(" advTm=\"{after}\""));
    }
    let way = if direction.is_empty() {
        String::new()
    } else {
        format!(" dir=\"{}\"", escape(&direction))
    };
    let child = match (kind, extension(kind)) {
        (TransitionKind::None, _) => String::new(),
        (TransitionKind::Morph, _) => "<p159:morph option=\"byObject\"/>".to_owned(),
        (_, Some(("p15", _))) => format!("<p15:prstTrans prst=\"{}\"/>", kind.name()),
        (_, Some((prefix, _))) => format!("<{prefix}:{}{way}/>", kind.name()),
        (_, None) => format!("<p:{}{way}/>", kind.name()),
    };
    let fallback = match extension(kind) {
        Some(_) => "<p:fade/>".to_owned(),
        None => child.clone(),
    };
    let (prefix, namespace) = extension(kind).unwrap_or(("p14", P14));
    // `p14:dur` carries the exact length; `spd` is what older readers take.
    let declared = if prefix == "p14" {
        String::new()
    } else {
        format!(" xmlns:{prefix}=\"{namespace}\"")
    };
    let text = format!(
        "<mc:AlternateContent xmlns:mc=\"{MC}\"><mc:Choice xmlns:p14=\"{P14}\"{declared} Requires=\"{prefix}\">\
         <p:transition p14:dur=\"{duration}\"{attributes}>{child}</p:transition></mc:Choice>\
         <mc:Fallback><p:transition{attributes}>{fallback}</p:transition></mc:Fallback></mc:AlternateContent>"
    );
    let node = build(doc, &text)?;
    let kept: Vec<NodeId> = under(doc, node)
        .into_iter()
        .filter(|&n| xml::local(doc, n) == "transition")
        .collect();
    let source = doc.clone();
    for (number, transition) in kept.into_iter().enumerate() {
        // The old kind's element holds options the change does not name.
        if let (0, Some(element)) = (number, element) {
            let new = doc.children(transition).next();
            if let Some(new) = new {
                doc.remove(new)?;
            }
            let copy = doc.import(&source, element);
            if change.direction.is_some() {
                set(doc, copy, "dir", &direction)?;
            }
            append(doc, transition, copy)?;
        }
        if let Some(sound) = sound {
            let copy = doc.import(&source, sound);
            append(doc, transition, copy)?;
        }
    }
    place_transition(doc, node)
}

/// The deck's custom shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomShow {
    pub id: u32,
    pub name: String,
    pub slides: Vec<SlideId>,
}

impl Deck {
    /// The effects of a slide, the main sequence's first and then those a
    /// shape's click runs.
    pub fn effects(&self, id: SlideId) -> Result<Vec<EffectInfo>, PptxError> {
        let part = self.part(self.slide_part(id)?)?;
        let listed = if wrapped::held_twice(&part.doc) {
            effects_in(&wrapped::view(&part.doc, wrapped::Branch::Choice)?)
        } else {
            effects_in(&part.doc)
        };
        Ok(listed.into_iter().map(|e| e.2).collect())
    }

    pub fn custom_shows(&self) -> Vec<CustomShow> {
        let part = &self.presentation.part;
        let doc = &part.doc;
        let Some(list) = xml::child(doc, doc.root(), "custShowLst") else {
            return Vec::new();
        };
        doc.children(list)
            .filter_map(|show| {
                let id = xml::number(doc, show, "id")?;
                let slides = xml::child(doc, show, "sldLst").map_or_else(Vec::new, |slides| {
                    doc.children(slides)
                        .filter_map(|n| {
                            let name = part.target(xml::related(doc, n, "id")?)?;
                            self.presentation
                                .slides
                                .iter()
                                .find(|s| s.part == *name)
                                .map(|s| s.info.id)
                        })
                        .collect()
                });
                Some(CustomShow {
                    id,
                    name: xml::attr(doc, show, "name").unwrap_or_default().to_owned(),
                    slides,
                })
            })
            .collect()
    }
}

impl EditSession {
    fn shape_ids(doc: &XmlDoc) -> Vec<u32> {
        shapes::tree(doc).map_or_else(Vec::new, |tree| {
            under(doc, tree)
                .into_iter()
                .filter(|&n| xml::local(doc, n) == "cNvPr")
                .filter_map(|n| xml::number(doc, n, "id"))
                .collect()
        })
    }

    pub(super) fn draft_timing(
        &mut self,
        slide: SlideId,
        op: &TimingOp,
        drafts: &mut Drafts,
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        let name = self.deck.slide_part(slide)?.clone();
        match op {
            TimingOp::SetTransition { change } => {
                let was = self.deck.transition(slide)?;
                write_transition(&mut self.draft_part(drafts, &name)?.doc, &was, change)?;
                changed.slides.push(slide);
            }
            TimingOp::ApplyToAll => {
                let from = self.deck.part(&name)?;
                let (source, rels) = (from.doc.clone(), from.rels.clone());
                let node = transition_node(&source);
                let others: Vec<(SlideId, PartName)> = self
                    .deck
                    .slides()
                    .map(|s| s.id)
                    .filter(|&id| id != slide)
                    .map(|id| Ok((id, self.deck.slide_part(id)?.clone())))
                    .collect::<Result<_, PptxError>>()?;
                for (id, other) in others {
                    let part = self.draft_part(drafts, &other)?;
                    match node {
                        Some(node) => {
                            let copy = part.doc.import(&source, node);
                            place_transition(&mut part.doc, copy)?;
                            carry_sounds(part, &rels, copy)?;
                        }
                        None => {
                            if let Some(old) = transition_node(&part.doc) {
                                part.doc.remove(old)?;
                            }
                        }
                    }
                    changed.slides.push(id);
                }
            }
            _ => {
                let draft = self.draft_part(drafts, &name)?;
                let here = Self::shape_ids(&draft.doc);
                change_timing(&mut draft.doc, &here, op)?;
                changed.slides.push(slide);
            }
        }
        Ok(())
    }

    pub(super) fn draft_rehearsed(
        &mut self,
        timings: &[(SlideId, f64)],
        drafts: &mut Drafts,
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        for &(slide, ms) in timings {
            let name = self.deck.slide_part(slide)?.clone();
            let was = self.deck.transition(slide)?;
            let change = TransitionChange {
                after: Some(Some(ms)),
                ..TransitionChange::default()
            };
            let doc = &mut self.draft_part(drafts, &name)?.doc;
            if was.kind == TransitionKind::Unknown {
                // Nothing of a transition this cannot write is lost by
                // setting the one attribute.
                let found: Vec<NodeId> = transition_node(doc)
                    .map(|n| under(doc, n))
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|&n| xml::local(doc, n) == "transition")
                    .collect();
                let after = time_value(ms)?.to_string();
                for transition in found {
                    set(doc, transition, "advTm", &after)?;
                }
            } else {
                write_transition(doc, &was, &change)?;
            }
            changed.slides.push(slide);
        }
        // A show set not to use timings is set to use them.
        let props = self.deck.presentation.part.of_kind("/presProps").cloned();
        if let Some(props) = props {
            let part: &mut Part = self.draft_part(drafts, &props)?;
            let doc = &mut part.doc;
            if let Some(show) = xml::child(doc, doc.root(), "showPr") {
                if xml::flag(doc, show, "useTimings") == Some(false) {
                    set(doc, show, "useTimings", "1")?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn draft_custom_show(
        &mut self,
        op: &CustomShowOp,
        drafts: &mut Drafts,
        _changed: &mut Changed,
    ) -> Result<(), PptxError> {
        let shows = self.deck.custom_shows();
        let has = |id: u32| {
            shows
                .iter()
                .any(|s| s.id == id)
                .then_some(())
                .ok_or(PptxError::NoCustomShow(id))
        };
        let slide_list = |deck: &Deck, slides: &[SlideId]| -> Result<String, PptxError> {
            let part = &deck.presentation.part;
            let mut list = String::new();
            for &slide in slides {
                let name = deck.slide_part(slide)?;
                let id = part
                    .rels
                    .iter()
                    .find(|r| part.target(&r.id) == Some(name))
                    .ok_or(PptxError::NoSlide(slide.0))?;
                list.push_str(&format!("<p:sld r:id=\"{}\"/>", escape(&id.id)));
            }
            Ok(format!("<p:sldLst>{list}</p:sldLst>"))
        };
        let slides = match op {
            CustomShowOp::Add { slides, .. } | CustomShowOp::SetSlides { slides, .. } => {
                Some(slide_list(&self.deck, slides)?)
            }
            _ => None,
        };
        let name = self.deck.presentation.part.name.clone();
        let doc = &mut self.draft_part(drafts, &name)?.doc;
        let root = doc.root();
        let find = |doc: &XmlDoc, id: u32| {
            xml::child(doc, doc.root(), "custShowLst").and_then(|list| {
                doc.children(list)
                    .find(|&c| xml::number(doc, c, "id") == Some(id))
            })
        };
        match op {
            CustomShowOp::Add { name, .. } => {
                let list = match xml::child(doc, root, "custShowLst") {
                    Some(found) => found,
                    None => {
                        const AFTER: [&str; 6] = [
                            "photoAlbum",
                            "custDataLst",
                            "kinsoku",
                            "defaultTextStyle",
                            "modifyVerifier",
                            "extLst",
                        ];
                        let new = build(doc, "<p:custShowLst/>")?;
                        let at = doc
                            .children(root)
                            .position(|c| AFTER.contains(&xml::local(doc, c)))
                            .unwrap_or_else(|| doc.children(root).count());
                        doc.insert(root, at, new)?;
                        new
                    }
                };
                let id = shows
                    .iter()
                    .map(|s| s.id.saturating_add(1))
                    .max()
                    .unwrap_or(0);
                let show = build(
                    doc,
                    &format!(
                        "<p:custShow name=\"{}\" id=\"{id}\">{}</p:custShow>",
                        escape(name),
                        slides.unwrap_or_default()
                    ),
                )?;
                append(doc, list, show)?;
            }
            CustomShowOp::Remove { id } => {
                has(*id)?;
                if let Some(show) = find(doc, *id) {
                    doc.remove(show)?;
                }
                if let Some(list) = xml::child(doc, root, "custShowLst") {
                    if doc.children(list).next().is_none() {
                        doc.remove(list)?;
                    }
                }
            }
            CustomShowOp::Rename { id, name } => {
                has(*id)?;
                if let Some(show) = find(doc, *id) {
                    set(doc, show, "name", name)?;
                }
            }
            CustomShowOp::SetSlides { id, .. } => {
                has(*id)?;
                if let Some(show) = find(doc, *id) {
                    if let Some(old) = xml::child(doc, show, "sldLst") {
                        doc.remove(old)?;
                    }
                    let new = build(doc, &slides.unwrap_or_default())?;
                    doc.insert(show, 0, new)?;
                }
            }
        }
        Ok(())
    }
}
