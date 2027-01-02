// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Slides added, copied, removed, moved and changed (ECMA-376 Part 1, 19.2
//! and 19.3). A new part goes into the package at once, and it is the lists
//! that name it that undo takes back; a save leaves out what nothing names.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use kernkraft_opc::{Name, NodeId, PartName, Relationship, Target, XmlDoc};

use crate::deck::{Part, SlideId};
use crate::draw::content_xfrm;
use crate::parts::family;
use crate::shapes::{self, Shape, ShapeKind};
use crate::xml::{self, EMU_PER_POINT};
use crate::PptxError;

use super::body::{Body, BREAK};
use super::furniture::HeaderFooter;
use super::objects::paint;
use super::{guid, Changed, Drafts, EditSession, NewFill, RELATIONSHIPS};

/// The id of the first slide, and the least id of a master or layout
/// (ECMA-376 Part 1, `ST_SlideId`, `ST_SlideMasterId`).
const FIRST_SLIDE: u32 = 256;
/// The least and greatest side of a slide in EMU (`ST_SlideSizeCoordinate`):
/// one inch and fifty-six.
const SIDES: std::ops::RangeInclusive<i64> = 914_400..=51_206_400;
/// Placeholders a new slide does not take from its layout: PowerPoint adds
/// these only when headers and footers are turned on.
const FURNITURE: [&str; 3] = ["dt", "ftr", "sldNum"];
/// Placeholders that hold no text of their own until something is put in.
const WORDLESS: [&str; 7] = ["pic", "chart", "tbl", "dgm", "media", "clipArt", "sldImg"];
/// The name PowerPoint gives the slides that stood before the first section.
const FIRST_SECTION: &str = "Default Section";
/// The extension that holds sections, and its namespace (MS-PPTX 2.2.4).
const SECTIONS_URI: &str = "{521415D9-36F7-43E2-AB2F-B90AF26B5E84}";
const SECTIONS: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const KINDS: &str = "application/vnd.openxmlformats-officedocument.presentationml";
const THEME: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
const PRESENTATION: [&str; 2] = [
    "http://schemas.openxmlformats.org/presentationml/2006/main",
    "http://purl.oclc.org/ooxml/presentationml/main",
];

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SlideOp {
    /// A new slide with the placeholders of a layout of [`crate::Deck::layouts`],
    /// standing at place `at` in the list.
    Add {
        at: usize,
        layout: String,
    },
    /// A copy of each slide, after the last of them.
    Duplicate {
        slides: Vec<SlideId>,
    },
    Delete {
        slides: Vec<SlideId>,
    },
    /// Puts the slides at place `to` among those that stay.
    Move {
        slides: Vec<SlideId>,
        to: usize,
    },
    Hide {
        slides: Vec<SlideId>,
        hidden: bool,
    },
    ChangeLayout {
        slides: Vec<SlideId>,
        layout: String,
    },
    /// Gives placeholders back the place and look of their layout.
    Reset {
        slides: Vec<SlideId>,
    },
    /// The slide size in points. With `scale`, objects keep their proportions
    /// and the middle of the slide; text sizes stay.
    SetSize {
        width: f64,
        height: f64,
        scale: bool,
    },
    /// `None` follows the layout again.
    SetBackground {
        slides: Vec<SlideId>,
        fill: Option<NewFill>,
    },
    /// A picture behind each of the slides, stretched over it or tiled.
    #[serde(skip)]
    SetPictureBackground {
        slides: Vec<SlideId>,
        data: std::sync::Arc<[u8]>,
        tile: bool,
    },
    /// The notes as plain text, a line for each paragraph.
    SetNotes {
        slide: SlideId,
        text: String,
    },
    /// Names the section that starts at this slide, starting one where none
    /// does; `None` takes the slide's section into the one before.
    SetSection {
        at: SlideId,
        name: Option<String>,
    },
    /// The slides [`EditSession::copy_slides`] took, from this deck or
    /// another, put at place `at`.
    /// The date, number and footer of these slides, or with none named of
    /// every slide, masters and layouts with them.
    SetHeaderFooter {
        #[serde(default)]
        slides: Vec<SlideId>,
        settings: HeaderFooter,
    },
    /// What every notes page shows around its notes.
    SetNotesHeaderFooter {
        settings: HeaderFooter,
    },
    #[serde(skip)]
    Paste {
        at: usize,
        data: Vec<u8>,
        look: Look,
    },
}

/// How a pasted slide looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    /// As it did: its layout and master come with it.
    Source,
    /// As the deck it lands in: it takes the layout of the same name, or of
    /// the same kind, or the first.
    Target,
}

/// How far a part copied with a slide may be from it, link by link. Each link
/// is a call, and a thread's stack holds only so many.
const MOST_LINKED: usize = 64;

impl SlideOp {
    pub(super) fn name(&self) -> &'static str {
        match self {
            SlideOp::Add { .. } => "newSlide",
            SlideOp::Duplicate { .. } => "duplicateSlide",
            SlideOp::Delete { .. } => "deleteSlide",
            SlideOp::Move { .. } => "moveSlide",
            SlideOp::Hide { .. } => "hideSlide",
            SlideOp::ChangeLayout { .. } => "layout",
            SlideOp::Reset { .. } => "resetSlide",
            SlideOp::SetSize { .. } => "slideSize",
            SlideOp::SetBackground { .. } | SlideOp::SetPictureBackground { .. } => "background",
            SlideOp::SetNotes { .. } => "notes",
            SlideOp::SetSection { .. } => "section",
            SlideOp::Paste { .. } => "pasteSlides",
            SlideOp::SetHeaderFooter { .. } => "headerFooter",
            SlideOp::SetNotesHeaderFooter { .. } => "notesHeaderFooter",
        }
    }

    /// The slides the operation names.
    fn named(&self) -> &[SlideId] {
        match self {
            SlideOp::Duplicate { slides }
            | SlideOp::Delete { slides }
            | SlideOp::Move { slides, .. }
            | SlideOp::Hide { slides, .. }
            | SlideOp::ChangeLayout { slides, .. }
            | SlideOp::Reset { slides }
            | SlideOp::SetBackground { slides, .. }
            | SlideOp::SetPictureBackground { slides, .. }
            | SlideOp::SetHeaderFooter { slides, .. } => slides,
            SlideOp::SetNotes { slide, .. } => std::slice::from_ref(slide),
            SlideOp::SetSection { at, .. } => std::slice::from_ref(at),
            SlideOp::Add { .. }
            | SlideOp::SetSize { .. }
            | SlideOp::SetNotesHeaderFooter { .. }
            | SlideOp::Paste { .. } => &[],
        }
    }
}

pub(super) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(super) fn namespaces(strict: bool) -> String {
    let at = usize::from(strict);
    format!(
        "xmlns:a=\"{}\" xmlns:p=\"{}\" xmlns:r=\"{}\"",
        super::DRAWING[at],
        PRESENTATION[at],
        RELATIONSHIPS[at]
    )
}

/// Puts the elements written in `text` into `parent` from place `at`.
pub(super) fn graft(
    doc: &mut XmlDoc,
    parent: NodeId,
    at: usize,
    text: &str,
) -> Result<Vec<NodeId>, PptxError> {
    let wrapped = format!("<w {}>{text}</w>", namespaces(xml::is_strict(doc)));
    let from = XmlDoc::parse(wrapped.into_bytes().into(), &Default::default())?;
    let children: Vec<NodeId> = from.children(from.root()).collect();
    let mut made = Vec::with_capacity(children.len());
    for (offset, node) in children.into_iter().enumerate() {
        let copy = doc.import(&from, node);
        doc.insert(parent, at + offset, copy)?;
        made.push(copy);
    }
    Ok(made)
}

/// The end of a parent's children, before any of `after`.
pub(super) fn before(doc: &XmlDoc, parent: NodeId, after: &[&str]) -> usize {
    let mut count = 0;
    for child in doc.children(parent) {
        if after.contains(&xml::local(doc, child)) {
            break;
        }
        count += 1;
    }
    count
}

fn plain<'a>(local: &'a str) -> Name<'a> {
    Name {
        namespace: None,
        prefix: "",
        local,
    }
}

fn entries(doc: &XmlDoc, list: &str) -> Vec<NodeId> {
    xml::child(doc, doc.root(), list)
        .map(|node| doc.children(node).collect())
        .unwrap_or_default()
}

/// The slides as the presentation lists them.
fn listed(doc: &XmlDoc) -> Vec<(u32, NodeId)> {
    entries(doc, "sldIdLst")
        .into_iter()
        .filter_map(|n| Some((xml::number(doc, n, "id")?, n)))
        .collect()
}

fn section_nodes(doc: &XmlDoc) -> Option<NodeId> {
    let list = xml::child(doc, doc.root(), "extLst")?;
    doc.children(list)
        .filter_map(|ext| doc.children(ext).next())
        .find(|&n| doc.name(n).local == "sectionLst")
}

/// Which section each slide is in.
fn membership(doc: &XmlDoc) -> HashMap<u32, usize> {
    let mut out = HashMap::new();
    let Some(list) = section_nodes(doc) else {
        return out;
    };
    for (at, section) in doc.children(list).enumerate() {
        for ids in doc.children(section) {
            for id in doc.children(ids) {
                if let Some(id) = xml::number(doc, id, "id") {
                    out.insert(id, at);
                }
            }
        }
    }
    out
}

/// Rewrites each section's list from the order of the slides. A slide of
/// `moved`, or one in no section, joins that of the slide before it.
fn refile(
    doc: &mut XmlDoc,
    was: &HashMap<u32, usize>,
    moved: &HashSet<u32>,
) -> Result<(), PptxError> {
    let Some(list) = section_nodes(doc) else {
        return Ok(());
    };
    let mut current = 0;
    let mut filed: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for (id, _) in listed(doc) {
        if !moved.contains(&id) {
            current = was.get(&id).copied().map_or(current, |s| s.max(current));
        }
        filed.entry(current).or_default().push(id);
    }
    let sections: Vec<NodeId> = doc.children(list).collect();
    for (at, section) in sections.into_iter().enumerate() {
        write_section(doc, section, filed.get(&at).map_or(&[], Vec::as_slice))?;
    }
    Ok(())
}

fn write_section(doc: &mut XmlDoc, section: NodeId, slides: &[u32]) -> Result<(), PptxError> {
    let Some(ids) = doc
        .children(section)
        .find(|&n| doc.name(n).local == "sldIdLst")
    else {
        return Ok(());
    };
    let old: Vec<NodeId> = doc.children(ids).collect();
    for node in old {
        doc.remove(node)?;
    }
    let prefix = doc.name(ids).prefix.to_owned();
    let namespace = doc.name(ids).namespace.map(str::to_owned);
    for (at, slide) in slides.iter().enumerate() {
        let node = doc.create_element(Name {
            namespace: namespace.as_deref(),
            prefix: &prefix,
            local: "sldId",
        })?;
        doc.set_attr(node, plain("id"), &slide.to_string())?;
        doc.insert(ids, at, node)?;
    }
    Ok(())
}

fn section_xml(name: &str) -> String {
    format!(
        "<p14:section xmlns:p14=\"{SECTIONS}\" name=\"{}\" id=\"{}\"><p14:sldIdLst/></p14:section>",
        escape(name),
        guid()
    )
}

/// The placeholders of a layout a slide takes, each as a new shape's XML,
/// numbered from `id`.
fn placeholder_xml(doc: &XmlDoc, shape: &Shape, id: u32) -> Option<String> {
    let kind = shape.placeholder.as_ref()?.kind.as_str();
    let ph = xml::path(doc, shape.node, &["nvSpPr", "nvPr", "ph"])?;
    let attributes: String = ["type", "orient", "sz", "idx"]
        .iter()
        .filter_map(|&name| Some(format!(" {name}=\"{}\"", escape(xml::attr(doc, ph, name)?))))
        .collect();
    let body = if WORDLESS.contains(&kind) {
        ""
    } else {
        "<p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>"
    };
    Some(format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
         <p:nvPr><p:ph{attributes}/></p:nvPr></p:nvSpPr><p:spPr/>{body}</p:sp>",
        escape(&shape.name)
    ))
}

fn wanted(shape: &Shape) -> bool {
    shape
        .placeholder
        .as_ref()
        .is_some_and(|p| !FURNITURE.contains(&p.kind.as_str()))
}

pub(super) fn top_shapes(doc: &XmlDoc) -> Vec<Shape> {
    shapes::tree(doc)
        .map(|tree| shapes::children(doc, tree))
        .unwrap_or_default()
}

pub(super) fn greatest_id(doc: &XmlDoc) -> u32 {
    let mut open = vec![doc.root()];
    let mut greatest = 1;
    while let Some(node) = open.pop() {
        if xml::local(doc, node) == "cNvPr" {
            greatest = greatest.max(xml::number(doc, node, "id").unwrap_or(0));
        }
        open.extend(doc.children(node));
    }
    greatest
}

fn descendants(doc: &XmlDoc, node: NodeId) -> Vec<NodeId> {
    let mut out = vec![node];
    let mut at = 0;
    while at < out.len() {
        let children: Vec<NodeId> = doc.children(out[at]).collect();
        out.extend(children);
        at += 1;
    }
    out
}

/// Takes away the children `keep` does not name and the attributes of `drop`.
fn strip(doc: &mut XmlDoc, node: NodeId, keep: &[&str], drop: &[&str]) -> Result<(), PptxError> {
    let gone: Vec<NodeId> = doc
        .children(node)
        .filter(|&c| !keep.contains(&xml::local(doc, c)))
        .collect();
    for child in gone {
        doc.remove(child)?;
    }
    for name in drop {
        doc.remove_attr(node, None, name);
    }
    Ok(())
}

/// Removes what a placeholder says of its own place and look.
fn reset(doc: &mut XmlDoc, shape: &Shape) -> Result<(), PptxError> {
    if let Some(properties) = xml::child(doc, shape.node, "spPr") {
        if shape.kind == ShapeKind::Picture {
            if let Some(place) = xml::a_child(doc, properties, "xfrm") {
                doc.remove(place)?;
            }
        } else {
            strip(doc, properties, &[], &[])?;
        }
    }
    if shape.kind == ShapeKind::Shape {
        if let Some(style) = xml::child(doc, shape.node, "style") {
            doc.remove(style)?;
        }
    }
    let Some(body) = xml::child(doc, shape.node, "txBody") else {
        return Ok(());
    };
    for node in descendants(doc, body) {
        match xml::local(doc, node) {
            "bodyPr" => strip(
                doc,
                node,
                &[],
                &[
                    "rot",
                    "vert",
                    "wrap",
                    "lIns",
                    "tIns",
                    "rIns",
                    "bIns",
                    "anchor",
                    "anchorCtr",
                    "numCol",
                    "spcCol",
                    "upright",
                ],
            )?,
            "lstStyle" => strip(doc, node, &[], &[])?,
            "pPr" => strip(
                doc,
                node,
                &[],
                &[
                    "marL", "marR", "indent", "algn", "defTabSz", "rtl", "fontAlgn",
                ],
            )?,
            "rPr" | "endParaRPr" => strip(
                doc,
                node,
                &["hlinkClick", "hlinkMouseOver"],
                &[
                    "sz",
                    "b",
                    "i",
                    "u",
                    "strike",
                    "kern",
                    "cap",
                    "spc",
                    "baseline",
                    "normalizeH",
                ],
            )?,
            _ => {}
        }
    }
    Ok(())
}

/// Moves and resizes the objects of a part for a slide of another size.
pub(super) fn scale(doc: &mut XmlDoc, factor: f64, shift: (f64, f64)) -> Result<(), PptxError> {
    let Some(tree) = shapes::tree(doc) else {
        return Ok(());
    };
    for node in descendants(doc, tree) {
        match xml::local(doc, node) {
            "gridCol" => times(doc, node, "w", factor, 0.0)?,
            "tr" => times(doc, node, "h", factor, 0.0)?,
            _ => {}
        }
    }
    let mut shown = Vec::new();
    for node in doc.children(tree) {
        match super::objects::wrapped(doc, node) {
            // What stands for an object in older programs is scaled with it.
            Some((choice, fallback)) => {
                shown.extend(shapes::read(doc, choice));
                shown.extend(fallback.and_then(|f| shapes::read(doc, f)));
            }
            None => shown.extend(shapes::read(doc, node)),
        }
    }
    for shape in shown {
        let place = match shape.kind {
            ShapeKind::Frame => xml::child(doc, shape.node, "xfrm"),
            ShapeKind::ContentPart => content_xfrm(doc, shape.node),
            ShapeKind::Group => {
                xml::child(doc, shape.node, "grpSpPr").and_then(|p| xml::a_child(doc, p, "xfrm"))
            }
            _ => xml::child(doc, shape.node, "spPr").and_then(|p| xml::a_child(doc, p, "xfrm")),
        };
        let Some(place) = place else {
            continue;
        };
        if let Some(off) = xml::a_child(doc, place, "off") {
            times(doc, off, "x", factor, shift.0)?;
            times(doc, off, "y", factor, shift.1)?;
        }
        if let Some(ext) = xml::a_child(doc, place, "ext") {
            times(doc, ext, "cx", factor, 0.0)?;
            times(doc, ext, "cy", factor, 0.0)?;
        }
    }
    Ok(())
}

/// Sets a whole number to `factor` times itself and `shift`.
fn times(
    doc: &mut XmlDoc,
    node: NodeId,
    name: &str,
    factor: f64,
    shift: f64,
) -> Result<(), PptxError> {
    let Some(value) = xml::number::<i64>(doc, node, name) else {
        return Ok(());
    };
    // Coordinates are far inside what a double holds exactly.
    let new = (value as f64 * factor + shift).round() as i64;
    Ok(doc.set_attr(node, plain(name), &new.to_string())?)
}

/// The paragraphs of new notes: `text`'s lines, `U+000B` breaking a line
/// within one.
fn notes_shapes(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let pieces: Vec<String> = line
                .split(BREAK)
                .map(|piece| match piece {
                    "" => String::new(),
                    piece => format!("<a:r><a:t>{}</a:t></a:r>", escape(piece)),
                })
                .collect();
            format!("<a:p>{}</a:p>", pieces.join("<a:br/>"))
        })
        .collect()
}

/// Makes the text of the notes `body` read as `text`, as typing would: what
/// is not changed keeps its paragraphs, runs, fields and links.
fn retype(doc: &mut XmlDoc, body: NodeId, text: &str) -> Result<(), PptxError> {
    // A field shows what is stored with it.
    let stored = |_: &str| None;
    let mut body = super::body_at(doc, body, &stored);
    let lines: Vec<&str> = text.split('\n').collect();
    let old: Vec<String> = body
        .paragraphs()
        .into_iter()
        .map(|p| body.text(p))
        .collect();
    if old.is_empty() {
        let end = body.doc.children(body.node).count();
        graft(body.doc, body.node, end, &notes_shapes(text))?;
        return Ok(());
    }
    // From the end, so that the paragraphs before keep their numbers.
    for step in steps(&old, &lines).into_iter().rev() {
        match step {
            Step::Change(at, line) => change_line(&mut body, at, line)?,
            Step::Remove(at) => {
                let paragraph = body.paragraph(at)?;
                body.doc.remove(paragraph)?;
            }
            Step::Add(before, line) => {
                // The new paragraph takes after the one it follows.
                let at = if before == 0 {
                    body.split_paragraph(0, 0)?;
                    0
                } else {
                    let paragraph = body.paragraph(before - 1)?;
                    let end = body.text(paragraph).len();
                    body.split_paragraph(before - 1, end)?;
                    before
                };
                let paragraph = body.paragraph(at)?;
                insert_text(&mut body, paragraph, 0, line)?;
            }
        }
    }
    Ok(())
}

/// One change to a list of paragraphs, by their numbers as they were.
enum Step<'a> {
    Change(usize, &'a str),
    Remove(usize),
    /// A line added before the paragraph of this number.
    Add(usize, &'a str),
}

/// The most pairs of paragraphs compared one with another.
const COMPARED: usize = 4_000_000;

/// What turns the paragraphs `old` into `new`, the unchanged ones left be.
fn steps<'a>(old: &[String], new: &[&'a str]) -> Vec<Step<'a>> {
    let (n, m) = (old.len(), new.len());
    // The longest run of paragraphs both have, in order: `long[i][j]` is its
    // length from `old[i]` and `new[j]` on.
    let width = m + 1;
    let compared = (n + 1).saturating_mul(width) <= COMPARED;
    let mut long = vec![0u32; if compared { (n + 1) * width } else { 0 }];
    if compared {
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                long[i * width + j] = if old[i] == new[j] {
                    long[(i + 1) * width + j + 1] + 1
                } else {
                    long[(i + 1) * width + j].max(long[i * width + j + 1])
                };
            }
        }
    }
    let mut kept = Vec::new();
    let (mut i, mut j) = (0, 0);
    while compared && i < n && j < m {
        if old[i] == new[j] {
            kept.push((i, j));
            i += 1;
            j += 1;
        } else if long[(i + 1) * width + j] >= long[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    kept.push((n, m));
    // Between two kept ones, the changed are taken pair by pair.
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (to_i, to_j) in kept {
        let pairs = (to_i - i).min(to_j - j);
        out.extend((0..pairs).map(|k| Step::Change(i + k, new[j + k])));
        out.extend((i + pairs..to_i).map(Step::Remove));
        out.extend(new[j + pairs..to_j].iter().map(|l| Step::Add(i + pairs, l)));
        (i, j) = (to_i + 1, to_j + 1);
    }
    out
}

/// Types the part of `line` that differs over that part of the paragraph.
fn change_line(body: &mut Body<'_>, at: usize, line: &str) -> Result<(), PptxError> {
    let paragraph = body.paragraph(at)?;
    let old = body.text(paragraph);
    let head: usize = old
        .chars()
        .zip(line.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let tail: usize = old[head..]
        .chars()
        .rev()
        .zip(line[head..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let style = body.delete_in(paragraph, head, old.len() - tail)?;
    // Text typed over other text takes the look of the first of it.
    let middle = line[head..line.len() - tail].replace(kernkraft_typeset::paragraph::OBJECT, "");
    if !middle.is_empty() {
        body.insert_in(paragraph, head, &middle, style)?;
    }
    Ok(())
}

fn insert_text(
    body: &mut Body<'_>,
    paragraph: NodeId,
    offset: usize,
    text: &str,
) -> Result<(), PptxError> {
    // The character an equation shows as is not typed for one.
    let text = text.replace(kernkraft_typeset::paragraph::OBJECT, "");
    if !text.is_empty() {
        body.insert_in(paragraph, offset, &text, None)?;
    }
    Ok(())
}

/// A shape tree holding a slide's picture and a body for text.
fn notes_tree(paragraphs: &str) -> String {
    format!(
        "<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/>\
         <p:txBody><a:bodyPr/><a:lstStyle/>{paragraphs}</p:txBody></p:sp></p:spTree></p:cSld>"
    )
}

impl EditSession {
    pub(super) fn draft_part<'a>(
        &self,
        drafts: &'a mut Drafts,
        name: &PartName,
    ) -> Result<&'a mut Part, PptxError> {
        if !drafts.parts.contains_key(name) {
            let before = self.deck.part(name)?;
            let draft = Part::clone(&before);
            drafts.parts.insert(name.clone(), (before, draft));
        }
        drafts
            .parts
            .get_mut(name)
            .map(|(_, draft)| draft)
            .ok_or_else(|| PptxError::Unsupported(name.as_str().to_owned()))
    }

    fn presentation_name(&self) -> PartName {
        self.deck.presentation.part.name.clone()
    }

    fn check_slides(&self, slides: &[SlideId]) -> Result<HashSet<u32>, PptxError> {
        if slides.is_empty() {
            return Err(PptxError::BadValue("no slides".to_owned()));
        }
        for &id in slides {
            if id.is_design() {
                return Err(PptxError::NoSlide(id.0));
            }
            self.deck.slide_part(id)?;
        }
        Ok(slides.iter().map(|s| s.0).collect())
    }

    fn layout_named(&self, id: &str) -> Result<PartName, PptxError> {
        self.deck
            .layouts()?
            .iter()
            .find(|l| l.id == id)
            .map(|_| PartName::new(id))
            .ok_or_else(|| PptxError::BadValue(id.to_owned()))?
            .map_err(PptxError::from)
    }

    /// Names a new slide's part in the list at place `at`, and gives its id.
    pub(super) fn list_slide(
        &mut self,
        drafts: &mut Drafts,
        part: &PartName,
        at: usize,
    ) -> Result<SlideId, PptxError> {
        let name = self.presentation_name();
        let presentation = self.draft_part(drafts, &name)?;
        let was = membership(&presentation.doc);
        let slides = listed(&presentation.doc);
        let id = slides
            .iter()
            .map(|(id, _)| *id)
            .max()
            .map_or(FIRST_SLIDE, |id| id.saturating_add(1))
            .max(FIRST_SLIDE);
        let strict = xml::is_strict(&presentation.doc);
        let kind = format!("{}/slide", RELATIONSHIPS[usize::from(strict)]);
        let rel = super::relate(presentation, kind, Target::Part(part.clone()));
        let doc = &mut presentation.doc;
        let top = doc.root();
        let list = match xml::child(doc, top, "sldIdLst") {
            Some(list) => list,
            None => {
                let after = before(
                    doc,
                    top,
                    &["sldSz", "notesSz", "smartTags", "embeddedFontLst"],
                );
                graft(doc, top, after, "<p:sldIdLst/>")?[0]
            }
        };
        let at = at.min(slides.len());
        graft(
            doc,
            list,
            at,
            &format!("<p:sldId id=\"{id}\" r:id=\"{rel}\"/>"),
        )?;
        refile(doc, &was, &HashSet::from([id]))?;
        Ok(SlideId(id))
    }

    fn add_slide(
        &mut self,
        drafts: &mut Drafts,
        at: usize,
        layout: &str,
    ) -> Result<SlideId, PptxError> {
        let layout = self.layout_named(layout)?;
        let from = self.deck.part(&layout)?;
        let strict = xml::is_strict(&self.deck.presentation.part.doc);
        let mut next = 2;
        let held: String = top_shapes(&from.doc)
            .iter()
            .filter(|s| wanted(s))
            .filter_map(|s| {
                let made = placeholder_xml(&from.doc, s, next)?;
                next += 1;
                Some(made)
            })
            .collect();
        let slide = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sld {}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{held}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
            namespaces(strict)
        );
        let name = self.deck.free_name("/ppt/slides/slide1.xml")?;
        self.deck.package.set_part(
            name.clone(),
            &format!("{KINDS}.slide+xml"),
            slide.into_bytes(),
        )?;
        let kind = format!("{}/slideLayout", RELATIONSHIPS[usize::from(strict)]);
        self.deck
            .package
            .relate(Some(&name), &kind, Target::Part(layout.clone()))?;
        let place = at.min(self.deck.presentation.slides.len());
        self.furnish(drafts, &name, &layout, place)?;
        self.list_slide(drafts, &name, at)
    }

    /// A copy of a part and of what only it holds. Pictures, sounds, 3-D models
    /// and what the deck shares stay the one part; `copied` maps what has been.
    fn copy_part(
        &mut self,
        name: &PartName,
        copied: &mut BTreeMap<PartName, PartName>,
        depth: usize,
    ) -> Result<PartName, PptxError> {
        const SHARED: [&str; 7] = [
            "/slide",
            "/slideLayout",
            "/slideMaster",
            "/notesMaster",
            "/theme",
            "/image",
            "/model3d",
        ];
        const SOUNDS: [&str; 3] = ["/audio", "/video", "/media"];
        if let Some(done) = copied.get(name) {
            return Ok(done.clone());
        }
        if depth > MOST_LINKED {
            return Err(PptxError::Unsupported(
                "a slide with so long a chain of linked parts".to_owned(),
            ));
        }
        let new = self.deck.free_name(name.as_str())?;
        let content = self
            .deck
            .package
            .content_type(name)
            .unwrap_or_default()
            .to_owned();
        let (bytes, rels) = match self.deck.edited.get(name) {
            Some(part) => (part.doc.to_bytes(), part.rels.clone()),
            None => (
                self.deck.package.part(name)?.into_owned(),
                self.deck.package.relationships(Some(name))?,
            ),
        };
        self.deck.package.set_part(new.clone(), &content, bytes)?;
        copied.insert(name.clone(), new.clone());
        let mut wanted = Vec::with_capacity(rels.len());
        for rel in rels {
            let target = match &rel.target {
                Target::Part(to) => {
                    let shared = SHARED.iter().chain(&SOUNDS).any(|k| rel.kind.ends_with(k));
                    Target::Part(match copied.get(to) {
                        // A notes slide names its slide: the new one.
                        Some(done) => done.clone(),
                        None if shared || self.deck.package.part(to).is_err() => to.clone(),
                        None => self.copy_part(to, copied, depth + 1)?,
                    })
                }
                other => other.clone(),
            };
            wanted.push(Relationship { target, ..rel });
        }
        self.deck.package.set_relationships(Some(&new), &wanted)?;
        Ok(new)
    }

    fn delete_slides(&mut self, drafts: &mut Drafts, slides: &[SlideId]) -> Result<(), PptxError> {
        let gone = self.check_slides(slides)?;
        let gone_parts: BTreeSet<PartName> = slides
            .iter()
            .map(|&id| self.deck.slide_part(id).cloned())
            .collect::<Result<_, _>>()?;
        let name = self.presentation_name();
        let presentation = self.draft_part(drafts, &name)?;
        let was = membership(&presentation.doc);
        let mut ids = HashSet::new();
        for (id, node) in listed(&presentation.doc) {
            if gone.contains(&id) {
                if let Some(rel) = xml::related(&presentation.doc, node, "id") {
                    ids.insert(rel.to_owned());
                }
                presentation.doc.remove(node)?;
            }
        }
        // Custom shows name slides by the same relationships.
        let shows: Vec<NodeId> = entries(&presentation.doc, "custShowLst")
            .into_iter()
            .flat_map(|show| descendants(&presentation.doc, show))
            .filter(|&n| {
                xml::local(&presentation.doc, n) == "sld"
                    && xml::related(&presentation.doc, n, "id").is_some_and(|r| ids.contains(r))
            })
            .collect();
        for node in shows {
            presentation.doc.remove(node)?;
        }
        presentation.rels.retain(|r| !ids.contains(&r.id));
        refile(&mut presentation.doc, &was, &HashSet::new())?;

        // Links on the slides that stay lead nowhere now.
        let staying: Vec<PartName> = self
            .deck
            .presentation
            .slides
            .iter()
            .filter(|s| !gone.contains(&s.info.id.0))
            .map(|s| s.part.clone())
            // A button on a master or layout may jump to a slide too, and a
            // part still linked to is still saved.
            .chain(self.deck.design.values().map(|(part, _)| part.clone()))
            .collect();
        for name in staying {
            let rels = match self.deck.edited.get(&name) {
                Some(part) => part.rels.clone(),
                None => self.deck.package.relationships(Some(&name))?,
            };
            let dead: HashSet<String> = rels
                .into_iter()
                .filter(|r| matches!(&r.target, Target::Part(p) if gone_parts.contains(p)))
                .map(|r| r.id)
                .collect();
            if dead.is_empty() {
                continue;
            }
            let part = self.draft_part(drafts, &name)?;
            let links: Vec<NodeId> = descendants(&part.doc, part.doc.root())
                .into_iter()
                .filter(|&n| {
                    xml::local(&part.doc, n).starts_with("hlink")
                        && xml::related(&part.doc, n, "id").is_some_and(|r| dead.contains(r))
                })
                .collect();
            for link in links {
                part.doc.remove(link)?;
            }
            part.rels.retain(|r| !dead.contains(&r.id));
        }
        Ok(())
    }

    fn move_slides(
        &mut self,
        drafts: &mut Drafts,
        slides: &[SlideId],
        to: usize,
    ) -> Result<(), PptxError> {
        let moving = self.check_slides(slides)?;
        let name = self.presentation_name();
        let presentation = self.draft_part(drafts, &name)?;
        let doc = &mut presentation.doc;
        let was = membership(doc);
        let order = listed(doc);
        let Some(list) = xml::child(doc, doc.root(), "sldIdLst") else {
            return Ok(());
        };
        let to = to.min(order.iter().filter(|(id, _)| !moving.contains(id)).count());
        let moved: Vec<NodeId> = order
            .iter()
            .filter(|(id, _)| moving.contains(id))
            .map(|(_, n)| *n)
            .collect();
        let mut all: Vec<NodeId> = order
            .iter()
            .filter(|(id, _)| !moving.contains(id))
            .map(|(_, n)| *n)
            .collect();
        all.splice(to..to, moved);
        for (at, node) in all.into_iter().enumerate() {
            doc.move_to(node, list, at)?;
        }
        refile(doc, &was, &moving)
    }

    fn change_layout(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        layout: &PartName,
    ) -> Result<(), PptxError> {
        // Where placeholders stand now, before the layout they follow goes.
        let shown = self.inherited(slide)?;
        let new = self.deck.part(layout)?;
        let name = self.deck.slide_part(slide)?.clone();
        let part = self.draft_part(drafts, &name)?;
        for rel in &mut part.rels {
            if rel.kind.ends_with("/slideLayout") {
                rel.target = Target::Part(layout.clone());
            }
        }
        let mut offered: Vec<Shape> = top_shapes(&new.doc)
            .into_iter()
            .filter(|s| s.placeholder.is_some())
            .collect();
        let doc = &mut part.doc;
        for shape in top_shapes(doc) {
            let Some(held) = shape.placeholder.clone() else {
                continue;
            };
            let alike = |other: &Shape, exact: bool| {
                other.placeholder.as_ref().is_some_and(|p| {
                    family(&p.kind) == family(&held.kind) && (!exact || p.index == held.index)
                })
            };
            let found = offered
                .iter()
                .position(|o| alike(o, true))
                .or_else(|| offered.iter().position(|o| alike(o, false)));
            if let Some(at) = found {
                let taken = offered.remove(at);
                follow(doc, &shape, &new.doc, &taken)?;
                continue;
            }
            let empty = shape.kind == ShapeKind::Shape
                && xml::child(doc, shape.node, "txBody")
                    .is_none_or(|body| shapes::plain_text(doc, body).is_empty());
            if empty {
                doc.remove(shape.node)?;
                continue;
            }
            let Some(properties) = xml::child(doc, shape.node, "spPr") else {
                continue;
            };
            if xml::a_child(doc, properties, "xfrm").is_some() {
                continue;
            }
            if let Some(frame) = shown.get(&shape.id) {
                // Points to EMU: far inside what an integer holds.
                let emu = |v: f64| (v * EMU_PER_POINT).round() as i64;
                graft(
                    doc,
                    properties,
                    0,
                    &format!(
                        "<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
                        emu(frame.rect.x),
                        emu(frame.rect.y),
                        emu(frame.rect.width),
                        emu(frame.rect.height)
                    ),
                )?;
            }
        }
        let Some(tree) = shapes::tree(doc) else {
            return Ok(());
        };
        let mut next = greatest_id(doc);
        for offer in offered.iter().filter(|o| wanted(o)) {
            next = next.saturating_add(1);
            if let Some(made) = placeholder_xml(&new.doc, offer, next) {
                let at = before(doc, tree, &["extLst"]);
                graft(doc, tree, at, &made)?;
            }
        }
        Ok(())
    }

    /// Writes the fill in `written` behind the slide, or takes its own
    /// background away.
    fn set_background(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        written: Option<&str>,
    ) -> Result<(), PptxError> {
        let part = self.drafted(drafts, slide)?;
        let doc = &mut part.doc;
        let Some(content) = xml::child(doc, doc.root(), "cSld") else {
            return Err(PptxError::BadPosition);
        };
        if let Some(old) = xml::child(doc, content, "bg") {
            doc.remove(old)?;
        }
        if let Some(fill) = written {
            graft(
                doc,
                content,
                0,
                &format!("<p:bg><p:bgPr>{fill}<a:effectLst/></p:bgPr></p:bg>"),
            )?;
        }
        Ok(())
    }

    /// The notes master, made with a theme of its own where the deck has
    /// none.
    pub(super) fn notes_master(&mut self, drafts: &mut Drafts) -> Result<PartName, PptxError> {
        let name = self.presentation_name();
        let presentation = self.draft_part(drafts, &name)?;
        if let Some(found) = presentation.of_kind("/notesMaster") {
            return Ok(found.clone());
        }
        let strict = xml::is_strict(&presentation.doc);
        let kinds = RELATIONSHIPS[usize::from(strict)];
        let theme = self
            .deck
            .package
            .parts()
            .find(|p| p.as_str().starts_with("/ppt/theme/theme"))
            .cloned()
            .ok_or_else(|| PptxError::Unsupported("notes in a deck with no theme".to_owned()))?;
        let bytes = self.deck.package.part(&theme)?.into_owned();
        let copy = self.deck.free_name(theme.as_str())?;
        self.deck.package.set_part(copy.clone(), THEME, bytes)?;
        let master = self.deck.free_name("/ppt/notesMasters/notesMaster1.xml")?;
        let map: String = [
            ("bg1", "lt1"),
            ("tx1", "dk1"),
            ("bg2", "lt2"),
            ("tx2", "dk2"),
            ("accent1", "accent1"),
            ("accent2", "accent2"),
            ("accent3", "accent3"),
            ("accent4", "accent4"),
            ("accent5", "accent5"),
            ("accent6", "accent6"),
            ("hlink", "hlink"),
            ("folHlink", "folHlink"),
        ]
        .iter()
        .map(|(name, to)| format!(" {name}=\"{to}\""))
        .collect();
        let body = format!(
            "<p:notesMaster {}>{}<p:clrMap{map}/></p:notesMaster>",
            namespaces(strict),
            notes_tree("<a:p/>")
        );
        self.deck.package.set_part(
            master.clone(),
            &format!("{KINDS}.notesMaster+xml"),
            body.into_bytes(),
        )?;
        self.deck
            .package
            .relate(Some(&master), &format!("{kinds}/theme"), Target::Part(copy))?;
        let presentation = self.draft_part(drafts, &name)?;
        let rel = super::relate(
            presentation,
            format!("{kinds}/notesMaster"),
            Target::Part(master.clone()),
        );
        let doc = &mut presentation.doc;
        let top = doc.root();
        let at = before(
            doc,
            top,
            &["handoutMasterIdLst", "sldIdLst", "sldSz", "notesSz"],
        );
        graft(
            doc,
            top,
            at,
            &format!("<p:notesMasterIdLst><p:notesMasterId r:id=\"{rel}\"/></p:notesMasterIdLst>"),
        )?;
        Ok(master)
    }

    fn set_notes(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        text: &str,
    ) -> Result<(), PptxError> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let allowed = |c: char| !c.is_control() || matches!(c, '\t' | '\n') || c == BREAK;
        if !text.chars().all(allowed) {
            return Err(PptxError::BadValue("a control character".to_owned()));
        }
        let slide_name = self.deck.slide_part(slide)?.clone();
        let held = self.deck.part(&slide_name)?.of_kind("/notesSlide").cloned();
        if let Some(notes) = held {
            let part = self.draft_part(drafts, &notes)?;
            let shape = top_shapes(&part.doc)
                .into_iter()
                .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "body"))
                .ok_or_else(|| PptxError::Unsupported("notes with no place for text".to_owned()))?
                .node;
            let body = match xml::child(&part.doc, shape, "txBody") {
                Some(body) => body,
                // A notes body that never held text has none.
                None => {
                    let at = part
                        .doc
                        .children(shape)
                        .position(|c| xml::local(&part.doc, c) == "extLst")
                        .unwrap_or_else(|| part.doc.children(shape).count());
                    graft(
                        &mut part.doc,
                        shape,
                        at,
                        "<p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>",
                    )?;
                    xml::child(&part.doc, shape, "txBody").ok_or(PptxError::BadPosition)?
                }
            };
            return retype(&mut part.doc, body, &text);
        }
        if text.is_empty() {
            return Ok(());
        }
        let master = self.notes_master(drafts)?;
        let strict = xml::is_strict(&self.deck.presentation.part.doc);
        let kinds = RELATIONSHIPS[usize::from(strict)];
        let notes = self.deck.free_name("/ppt/notesSlides/notesSlide1.xml")?;
        let body = format!(
            "<p:notes {}>{}</p:notes>",
            namespaces(strict),
            notes_tree(&notes_shapes(&text))
        );
        self.deck.package.set_part(
            notes.clone(),
            &format!("{KINDS}.notesSlide+xml"),
            body.into_bytes(),
        )?;
        let package = &mut self.deck.package;
        package.relate(
            Some(&notes),
            &format!("{kinds}/notesMaster"),
            Target::Part(master.clone()),
        )?;
        package.relate(
            Some(&notes),
            &format!("{kinds}/slide"),
            Target::Part(slide_name),
        )?;
        let part = self.drafted(drafts, slide)?;
        super::relate(
            part,
            format!("{kinds}/notesSlide"),
            Target::Part(notes.clone()),
        );
        self.furnish_notes(drafts, slide, &notes, &master)
    }

    fn set_section(
        &mut self,
        drafts: &mut Drafts,
        at: SlideId,
        title: Option<&str>,
    ) -> Result<(), PptxError> {
        self.deck.slide_part(at)?;
        let name = self.presentation_name();
        let presentation = self.draft_part(drafts, &name)?;
        let doc = &mut presentation.doc;
        let order: Vec<u32> = listed(doc).into_iter().map(|(id, _)| id).collect();
        let Some(title) = title else {
            let Some(list) = section_nodes(doc) else {
                return Ok(());
            };
            let filed = membership(doc);
            let Some(&gone) = filed.get(&at.0) else {
                return Ok(());
            };
            let sections: Vec<NodeId> = doc.children(list).collect();
            if sections.len() == 1 {
                let ext = xml::child(doc, doc.root(), "extLst").and_then(|l| {
                    doc.children(l)
                        .find(|&e| doc.children(e).any(|c| c == list))
                });
                if let Some(ext) = ext {
                    doc.remove(ext)?;
                }
                return Ok(());
            }
            let into = gone.saturating_sub(1);
            doc.remove(sections[gone])?;
            let was = filed
                .into_iter()
                .map(|(id, s)| {
                    (
                        id,
                        if s == gone {
                            into
                        } else {
                            s - usize::from(s > gone)
                        },
                    )
                })
                .collect();
            return refile(doc, &was, &HashSet::new());
        };
        let list = match section_nodes(doc) {
            Some(list) => list,
            None => {
                let top = doc.root();
                let ext_list = match xml::child(doc, top, "extLst") {
                    Some(list) => list,
                    None => {
                        let end = doc.children(top).count();
                        graft(doc, top, end, "<p:extLst/>")?[0]
                    }
                };
                let end = doc.children(ext_list).count();
                let ext = graft(
                    doc,
                    ext_list,
                    end,
                    &format!(
                        "<p:ext uri=\"{SECTIONS_URI}\"><p14:sectionLst xmlns:p14=\"{SECTIONS}\"/></p:ext>"
                    ),
                )?[0];
                let list = doc.children(ext).next().ok_or(PptxError::BadPosition)?;
                // The slides before the new section have one of their own.
                if order.first() != Some(&at.0) {
                    let made = graft(doc, list, 0, &section_xml(FIRST_SECTION))?[0];
                    let split = order.iter().position(|&id| id == at.0).unwrap_or(0);
                    write_section(doc, made, &order[..split])?;
                }
                list
            }
        };
        let sections: Vec<NodeId> = doc.children(list).collect();
        let filed = membership(doc);
        let current = filed.get(&at.0).copied();
        let starts = current
            .is_some_and(|c| order.iter().find(|&id| filed.get(id) == Some(&c)) == Some(&at.0));
        if let (Some(current), true) = (current, starts) {
            doc.set_attr(sections[current], plain("name"), title)?;
            return Ok(());
        }
        let place = current.map_or(sections.len(), |c| c + 1);
        let made = graft(doc, list, place, &section_xml(title))?[0];
        let split = order.iter().position(|&id| id == at.0).unwrap_or(0);
        let rest: Vec<u32> = order[split..]
            .iter()
            .copied()
            .filter(|id| filed.get(id).copied() == current)
            .collect();
        if let Some(current) = current {
            let kept: Vec<u32> = order[..split]
                .iter()
                .copied()
                .filter(|id| filed.get(id) == Some(&current))
                .collect();
            write_section(doc, sections[current], &kept)?;
        }
        write_section(doc, made, &rest)
    }

    fn set_size(
        &mut self,
        drafts: &mut Drafts,
        width: f64,
        height: f64,
        scaled: bool,
    ) -> Result<(), PptxError> {
        // Points to EMU; a value out of range is refused below.
        let emu = |v: f64| (v * EMU_PER_POINT).round() as i64;
        let (cx, cy) = (emu(width), emu(height));
        if !SIDES.contains(&cx) || !SIDES.contains(&cy) {
            return Err(PptxError::BadValue(format!("{width} by {height} points")));
        }
        let (was_wide, was_high) = self.deck.size();
        let name = self.presentation_name();
        let presentation = self.draft_part(drafts, &name)?;
        let doc = &mut presentation.doc;
        let size = xml::child(doc, doc.root(), "sldSz").ok_or(PptxError::BadPosition)?;
        doc.set_attr(size, plain("cx"), &cx.to_string())?;
        doc.set_attr(size, plain("cy"), &cy.to_string())?;
        doc.remove_attr(size, None, "type");
        if !scaled {
            return Ok(());
        }
        let factor = (width / was_wide).min(height / was_high);
        let shift = (
            (width - was_wide * factor) / 2.0 * EMU_PER_POINT,
            (height - was_high * factor) / 2.0 * EMU_PER_POINT,
        );
        let presentation = self.deck.part(&name)?;
        let mut held: BTreeSet<PartName> = self
            .deck
            .presentation
            .slides
            .iter()
            .map(|s| s.part.clone())
            .collect();
        for layout in self.deck.layouts()? {
            held.insert(PartName::new(&layout.id)?);
        }
        for rel in &presentation.rels {
            if let (true, Target::Part(master)) = (rel.kind.ends_with("/slideMaster"), &rel.target)
            {
                held.insert(master.clone());
            }
        }
        for name in held {
            let part = self.draft_part(drafts, &name)?;
            scale(&mut part.doc, factor, shift)?;
        }
        Ok(())
    }

    pub(super) fn draft_slides(
        &mut self,
        op: &SlideOp,
        drafts: &mut Drafts,
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        changed.structure = true;
        // Masters and layouts are not in the list of slides.
        if let Some(id) = op.named().iter().find(|s| s.is_design()) {
            return Err(PptxError::NoSlide(id.0));
        }
        match op {
            SlideOp::Add { at, layout } => {
                let id = self.add_slide(drafts, *at, layout)?;
                changed.slides.push(id);
            }
            SlideOp::Duplicate { slides } => {
                let chosen = self.check_slides(slides)?;
                let all: Vec<(SlideId, PartName)> = self
                    .deck
                    .presentation
                    .slides
                    .iter()
                    .map(|s| (s.info.id, s.part.clone()))
                    .collect();
                let last = all
                    .iter()
                    .rposition(|(id, _)| chosen.contains(&id.0))
                    .unwrap_or(0);
                let copies = all.iter().filter(|(id, _)| chosen.contains(&id.0));
                for (at, (_, part)) in (last + 1..).zip(copies) {
                    // Links added since the file was read stand in the copy
                    // under the same ids.
                    let copy = self.copy_part(part, &mut BTreeMap::new(), 0)?;
                    let slide = self.list_slide(drafts, &copy, at)?;
                    self.anchor_comments(drafts, &copy, slide)?;
                    changed.slides.push(slide);
                }
            }
            SlideOp::Delete { slides } => {
                self.delete_slides(drafts, slides)?;
                changed.slides.clone_from(slides);
            }
            SlideOp::Move { slides, to } => {
                self.move_slides(drafts, slides, *to)?;
                changed.slides.clone_from(slides);
            }
            SlideOp::Hide { slides, hidden } => {
                self.check_slides(slides)?;
                for &slide in slides {
                    let doc = &mut self.drafted(drafts, slide)?.doc;
                    let top = doc.root();
                    if *hidden {
                        doc.set_attr(top, plain("show"), "0")?;
                    } else {
                        doc.remove_attr(top, None, "show");
                    }
                }
                changed.slides.clone_from(slides);
            }
            SlideOp::ChangeLayout { slides, layout } => {
                self.check_slides(slides)?;
                let layout = self.layout_named(layout)?;
                for &slide in slides {
                    self.change_layout(drafts, slide, &layout)?;
                }
                changed.slides.clone_from(slides);
            }
            SlideOp::Reset { slides } => {
                self.check_slides(slides)?;
                for &slide in slides {
                    let doc = &mut self.drafted(drafts, slide)?.doc;
                    for shape in top_shapes(doc) {
                        if shape.placeholder.is_some() {
                            reset(doc, &shape)?;
                        }
                    }
                }
                changed.slides.clone_from(slides);
            }
            SlideOp::SetSize {
                width,
                height,
                scale,
            } => {
                self.set_size(drafts, *width, *height, *scale)?;
                changed.slides = self.deck.slides().map(|s| s.id).collect();
            }
            SlideOp::SetBackground { slides, fill } => {
                self.check_slides(slides)?;
                let written = match fill {
                    Some(fill) => paint::fill(fill)?,
                    None => None,
                };
                for &slide in slides {
                    self.set_background(drafts, slide, written.as_deref())?;
                }
                changed.structure = false;
                changed.slides.clone_from(slides);
            }
            SlideOp::SetPictureBackground { slides, data, tile } => {
                self.check_slides(slides)?;
                for &slide in slides {
                    let embed = self.picture(drafts, slide, data)?;
                    let written = paint::picture_fill(&embed, *tile);
                    self.set_background(drafts, slide, Some(&written))?;
                }
                changed.structure = false;
                changed.slides.clone_from(slides);
            }
            SlideOp::SetNotes { slide, text } => {
                changed.structure = false;
                self.set_notes(drafts, *slide, text)?;
                changed.slides.push(*slide);
            }
            SlideOp::SetSection { at, name } => {
                self.set_section(drafts, *at, name.as_deref())?;
                changed.slides.push(*at);
            }
            SlideOp::SetHeaderFooter { slides, settings } => {
                changed.structure = false;
                changed.slides = self.set_header_footer(drafts, slides, settings)?;
            }
            SlideOp::SetNotesHeaderFooter { settings } => {
                changed.structure = false;
                self.set_notes_header_footer(drafts, settings)?;
            }
            SlideOp::Paste { at, data, look } => {
                changed.slides = self.paste_slides(drafts, *at, data, *look)?;
            }
        }
        Ok(())
    }
}

/// Gives a placeholder the type and index of the one it now follows.
fn follow(
    doc: &mut XmlDoc,
    shape: &Shape,
    layout: &XmlDoc,
    taken: &Shape,
) -> Result<(), PptxError> {
    let path: [&str; 3] = [
        match shape.kind {
            ShapeKind::Picture => "nvPicPr",
            ShapeKind::Frame => "nvGraphicFramePr",
            _ => "nvSpPr",
        },
        "nvPr",
        "ph",
    ];
    let Some(mine) = xml::path(doc, shape.node, &path) else {
        return Ok(());
    };
    let Some(theirs) = xml::path(layout, taken.node, &["nvSpPr", "nvPr", "ph"]) else {
        return Ok(());
    };
    for name in ["type", "idx"] {
        match xml::attr(layout, theirs, name) {
            Some(value) => doc.set_attr(mine, plain(name), value)?,
            None => doc.remove_attr(mine, None, name),
        }
    }
    Ok(())
}
