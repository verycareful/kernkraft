// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Between SmartArt and shapes: a diagram becomes a group of the shapes it
//! shows, and a shape's paragraphs become a diagram.

use std::collections::HashMap;

use kernkraft_diagram::edit::{self, Draft};
use kernkraft_diagram::library::KernLayout;
use kernkraft_drawing::{outline, Frame, Geometry, Size};
use kernkraft_opc::{Name, NodeId, PartName, Relationship, XmlDoc};
use kernkraft_scene::Rect;

use super::diagram::{diagram_of, refused};
use super::objects::Tree;
use super::{Changed, Drafts, EditSession, RELATIONSHIPS};
use crate::deck::{Part, SlideId};
use crate::shapes::{self, Shape, ShapeKind};
use crate::xml::{self, EMU_PER_POINT};
use crate::PptxError;

/// Text boxes that differ by less than this stand in the same place.
const SAME: f64 = 0.01;

/// Copies `node` of `from` to the end of `parent`, giving each relationship it
/// names the id `links` has for it.
fn carry(
    tree: &mut Tree<'_>,
    parent: NodeId,
    from: &XmlDoc,
    node: NodeId,
    links: &HashMap<String, String>,
) -> Result<NodeId, PptxError> {
    let copy = tree.doc.import(from, node);
    tree.append(parent, copy)?;
    let namespace = RELATIONSHIPS[usize::from(xml::is_strict(tree.doc))];
    let mut open = vec![copy];
    while let Some(at) = open.pop() {
        for local in super::objects::REFERENCES {
            let held = tree.doc.attr(at, Some(namespace), local);
            if let Some(id) = held.and_then(|id| links.get(id)).cloned() {
                let name = Name {
                    namespace: Some(namespace),
                    prefix: "r",
                    local,
                };
                tree.doc.set_attr(at, name, &id)?;
            }
        }
        open.extend(tree.doc.children(at));
    }
    Ok(copy)
}

fn emu(points: f64) -> i64 {
    // Within a slide's few thousand points.
    (points * EMU_PER_POINT).round() as i64
}

/// Where the text of a diagram's shape has to stand in a box of its own: a
/// shape's text stands in its preset's text box and turns with it.
fn apart(drawing: &XmlDoc, shape: NodeId) -> Result<Option<Frame>, PptxError> {
    let said = xml::child(drawing, shape, "txXfrm").and_then(|x| shapes::frame(drawing, x));
    let properties = xml::child(drawing, shape, "spPr");
    let own = properties
        .and_then(|p| xml::a_child(drawing, p, "xfrm"))
        .and_then(|x| shapes::frame(drawing, x));
    let (Some(said), Some(own), Some(properties)) = (said, own, properties) else {
        return Ok(None);
    };
    let size = Size {
        width: own.rect.width,
        height: own.rect.height,
    };
    let usual = match Geometry::read(drawing, properties)? {
        Some((geometry, adjustments)) => outline(&geometry, size, &adjustments)?.text_box,
        None => Rect {
            x: 0.0,
            y: 0.0,
            width: size.width,
            height: size.height,
        },
    };
    let same = said.rotation == 0.0
        && (said.rect.x - own.rect.x - usual.x).abs() < SAME
        && (said.rect.y - own.rect.y - usual.y).abs() < SAME
        && (said.rect.width - usual.width).abs() < SAME
        && (said.rect.height - usual.height).abs() < SAME;
    if same {
        return Ok(None);
    }
    // The text box turns about the shape's middle with the shape, and about
    // its own by its own turn.
    let middle = |r: Rect| (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let ((cx, cy), (tx, ty)) = (middle(own.rect), middle(said.rect));
    let flip = |flipped: bool| if flipped { -1.0 } else { 1.0 };
    let (dx, dy) = (
        (tx - cx) * flip(own.flip_horizontal),
        (ty - cy) * flip(own.flip_vertical),
    );
    let (sin, cos) = own.rotation.to_radians().sin_cos();
    let (x, y) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
    Ok(Some(Frame {
        rect: Rect {
            x: x - said.rect.width / 2.0,
            y: y - said.rect.height / 2.0,
            ..said.rect
        },
        rotation: (own.rotation + said.rotation).rem_euclid(360.0),
        flip_horizontal: own.flip_horizontal,
        flip_vertical: own.flip_vertical,
    }))
}

/// Adds to `group` the shape a diagram's shape `source` shows, and the text
/// box its text needs where it has one of its own.
fn convert(
    tree: &mut Tree<'_>,
    group: NodeId,
    drawing: &XmlDoc,
    source: NodeId,
    links: &HashMap<String, String>,
) -> Result<(), PptxError> {
    let moved = apart(drawing, source)?;
    let body = xml::child(drawing, source, "txBody");
    let properties = xml::child(drawing, source, "spPr").ok_or(PptxError::BadPosition)?;
    let style =
        xml::child(drawing, source, "style").filter(|&s| drawing.children(s).next().is_some());
    let written = body.is_some_and(|b| !shapes::plain_text(drawing, b).trim().is_empty());
    let text_apart = moved.filter(|_| written);

    let (id, name) = tree.next("Shape");
    let made = tree.build_one(&format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr/></p:sp>"
    ))?;
    tree.append(group, made)?;
    let into = xml::child(tree.doc, made, "spPr").ok_or(PptxError::BadPosition)?;
    for child in drawing.children(properties) {
        carry(tree, into, drawing, child, links)?;
    }
    for (held, local) in [
        (style, "style"),
        (body.filter(|_| text_apart.is_none()), "txBody"),
    ] {
        if let Some(held) = held {
            let element = tree.build_one(&format!("<p:{local}/>"))?;
            tree.append(made, element)?;
            for child in drawing.children(held) {
                carry(tree, element, drawing, child, links)?;
            }
        }
    }

    let (Some(frame), Some(body)) = (text_apart, body) else {
        return Ok(());
    };
    let (id, name) = tree.next("TextBox");
    let turn = (frame.rotation * 60_000.0).round() as i64;
    let flips = format!(
        "{}{}",
        if frame.flip_horizontal {
            " flipH=\"1\""
        } else {
            ""
        },
        if frame.flip_vertical {
            " flipV=\"1\""
        } else {
            ""
        },
    );
    let made = tree.build_one(&format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr>\
         <p:spPr><a:xfrm rot=\"{turn}\"{flips}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr></p:sp>",
        emu(frame.rect.x),
        emu(frame.rect.y),
        emu(frame.rect.width),
        emu(frame.rect.height),
    ))?;
    tree.append(group, made)?;
    // The text keeps the style's font; the style's effects are the shape's.
    if let Some(style) = style {
        let element = tree.build_one("<p:style/>")?;
        tree.append(made, element)?;
        for child in drawing.children(style) {
            let copy = carry(tree, element, drawing, child, links)?;
            if xml::local(tree.doc, copy) == "effectRef" {
                let none = Name {
                    namespace: None,
                    prefix: "",
                    local: "idx",
                };
                tree.doc.set_attr(copy, none, "0")?;
            }
        }
    }
    let element = tree.build_one("<p:txBody/>")?;
    tree.append(made, element)?;
    for child in drawing.children(body) {
        carry(tree, element, drawing, child, links)?;
    }
    Ok(())
}

/// The level of a paragraph, from 0.
fn level(doc: &XmlDoc, paragraph: NodeId) -> u32 {
    xml::a_child(doc, paragraph, "pPr")
        .and_then(|p| xml::number(doc, p, "lvl"))
        .unwrap_or(0)
}

/// The items `paragraphs` make, each below the nearest before it of a higher
/// level. Their words are copied from the paragraphs afterwards.
fn drafts_of(doc: &XmlDoc, paragraphs: &[NodeId]) -> Vec<Draft> {
    // The items still open, each with its level.
    let mut open: Vec<(u32, Draft)> = Vec::new();
    let mut out: Vec<Draft> = Vec::new();
    let close = |open: &mut Vec<(u32, Draft)>, out: &mut Vec<Draft>, to: u32| {
        while open.last().is_some_and(|&(held, _)| held >= to) {
            if let Some((_, done)) = open.pop() {
                match open.last_mut() {
                    Some((_, above)) => above.children.push(done),
                    None => out.push(done),
                }
            }
        }
    };
    for &paragraph in paragraphs {
        let at = level(doc, paragraph);
        close(&mut open, &mut out, at);
        open.push((at, Draft::default()));
    }
    close(&mut open, &mut out, 0);
    out
}

fn ids_in_order(items: &[edit::Item], out: &mut Vec<String>) {
    for item in items {
        out.push(item.id.clone());
        ids_in_order(&item.children, out);
    }
}

impl EditSession {
    /// Replaces the diagram frame `shape` of `slide` with a group of the
    /// shapes it shows.
    pub(super) fn turn_into_shapes(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        shape: u32,
    ) -> Result<(), PptxError> {
        let on = diagram_of(self.drafted(drafts, slide)?, shape)?;
        let data = self.deck.part(&on.data)?;
        let stored = edit::drawing(&data.doc)
            .and_then(|id| self.drafted(drafts, slide).ok()?.target(id).cloned());
        let drawing: Part = match stored {
            Some(name) => (*self.deck.part(&name)?).clone(),
            None => {
                let parts = crate::draw::DiagramParts {
                    layout: &on.layout,
                    style: on.style.as_ref(),
                    colours: on.colours.as_ref(),
                };
                self.deck
                    .lay_out_diagram(slide, &data, &parts, on.size)?
                    .map_err(refused)?
            }
        };
        let container =
            xml::child(&drawing.doc, drawing.doc.root(), "spTree").ok_or_else(|| {
                PptxError::Unsupported("a diagram's drawing with no shapes".to_owned())
            })?;
        let sources: Vec<NodeId> = shapes::children(&drawing.doc, container)
            .into_iter()
            .filter(|s| !s.hidden && s.kind == ShapeKind::Shape)
            .map(|s| s.node)
            .collect();
        // What the drawing names by relationship, the slide names too.
        let draft = self.drafted(drafts, slide)?;
        let links: HashMap<String, String> = drawing
            .rels
            .iter()
            .map(|r| {
                let new = super::relate(draft, r.kind.clone(), r.target.clone());
                (r.id.clone(), new)
            })
            .collect();
        self.on_tree(drafts, changed, slide, |tree| {
            let found = tree.find(shape)?;
            let frame = found.shape.node;
            let parent = found.groups.last().copied().unwrap_or(tree.root);
            let at = tree
                .doc
                .children(parent)
                .position(|c| c == frame)
                .ok_or(PptxError::NoShape(shape))?;
            let size = tree.local(&found)?.rect;
            let (x, y, wide, tall) = (emu(size.x), emu(size.y), emu(size.width), emu(size.height));
            let name = super::slides::escape(&found.shape.name);
            let group = tree.build_one(&format!(
                "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{shape}\" name=\"{name}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
                 <p:grpSpPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{wide}\" cy=\"{tall}\"/>\
                 <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"{wide}\" cy=\"{tall}\"/></a:xfrm></p:grpSpPr></p:grpSp>"
            ))?;
            let from = xml::child(tree.doc, frame, "nvGraphicFramePr");
            let to = xml::child(tree.doc, group, "nvGrpSpPr");
            if let (Some(from), Some(to)) = (from, to) {
                tree.carry_identity(from, to)?;
            }
            tree.doc.remove(frame)?;
            tree.doc.insert(parent, at, group)?;
            tree.forget_parts(shape)?;
            for &source in &sources {
                convert(tree, group, &drawing.doc, source, &links)?;
            }
            Ok(vec![found.top])
        })
    }

    /// Replaces the shape `shape` of `slide` with a diagram of `chosen` whose
    /// items are its paragraphs.
    pub(super) fn make_from_text(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        shape: u32,
        chosen: &KernLayout,
    ) -> Result<(), PptxError> {
        let part = self.drafted(drafts, slide)?.clone();
        let doc = &part.doc;
        let tree = shapes::tree(doc).ok_or(PptxError::NoShape(shape))?;
        let (node, _) = shapes::find_shown(doc, tree, shape).ok_or(PptxError::NoShape(shape))?;
        let held = shapes::read(doc, node)
            .filter(|s: &Shape| s.kind == ShapeKind::Shape)
            .and_then(|_| xml::child(doc, node, "txBody"))
            .ok_or_else(|| PptxError::Unsupported("a shape that holds no text".to_owned()))?;
        let paragraphs: Vec<NodeId> = doc
            .children(held)
            .filter(|&p| {
                xml::local(doc, p) == "p" && !shapes::paragraph_text(doc, p).trim().is_empty()
            })
            .collect();
        if paragraphs.is_empty() {
            return Err(PptxError::Unsupported(
                "a shape that holds no text".to_owned(),
            ));
        }
        let made = self.new_diagram(drafts, slide, chosen, &drafts_of(doc, &paragraphs))?;
        let data = diagram_data_of(self.drafted(drafts, slide)?, made.data_id())?;
        // Links the paragraphs hold are the data part's to name.
        let links = self.carry_links(&data, &part, &paragraphs)?;
        let draft = &mut self.draft_part(drafts, &data)?.doc;
        let mut ids = Vec::new();
        ids_in_order(&edit::outline(draft).map_err(refused)?, &mut ids);
        let mut source = doc.clone();
        rename_links(&mut source, &paragraphs, &links)?;
        for (id, &paragraph) in ids.iter().zip(&paragraphs) {
            edit::set_paragraphs(draft, id, &source, &[paragraph]).map_err(refused)?;
        }
        self.on_tree(drafts, changed, slide, |tree| {
            let found = tree.find(shape)?;
            let old = found.shape.node;
            let parent = found.groups.last().copied().unwrap_or(tree.root);
            let at = tree
                .doc
                .children(parent)
                .position(|c| c == old)
                .ok_or(PptxError::NoShape(shape))?;
            let size = tree.local(&found)?;
            let name = super::slides::escape(&found.shape.name);
            let strict = xml::is_strict(tree.doc);
            let frame = tree.build_one(&made.frame(shape, &name, strict))?;
            // A placeholder stays one: the frame takes what the shape said of
            // itself.
            let said =
                xml::child(tree.doc, old, "nvSpPr").and_then(|n| xml::child(tree.doc, n, "nvPr"));
            let holder = xml::child(tree.doc, frame, "nvGraphicFramePr")
                .and_then(|n| xml::child(tree.doc, n, "nvPr").map(|p| (n, p)));
            if let (Some(said), Some((holder, empty))) = (said, holder) {
                tree.doc.remove(empty)?;
                tree.doc.remove(said)?;
                tree.append(holder, said)?;
            }
            let from = xml::child(tree.doc, old, "nvSpPr");
            let to = xml::child(tree.doc, frame, "nvGraphicFramePr");
            if let (Some(from), Some(to)) = (from, to) {
                tree.carry_identity(from, to)?;
            }
            tree.doc.remove(old)?;
            tree.doc.insert(parent, at, frame)?;
            tree.forget_parts(shape)?;
            tree.write_frame(frame, ShapeKind::Frame, size)?;
            Ok(vec![found.top])
        })?;
        self.redraw_diagram(drafts, slide, shape)?;
        changed.shapes.push(shape);
        Ok(())
    }

    /// Relates the data part `data` to what the links of `paragraphs` name in
    /// `slide`, giving each id's new one.
    fn carry_links(
        &mut self,
        data: &PartName,
        slide: &Part,
        paragraphs: &[NodeId],
    ) -> Result<HashMap<String, String>, PptxError> {
        let namespace = RELATIONSHIPS[usize::from(xml::is_strict(&slide.doc))];
        let mut named = Vec::new();
        let mut open = paragraphs.to_vec();
        while let Some(node) = open.pop() {
            named.extend(slide.doc.attr(node, Some(namespace), "id"));
            open.extend(slide.doc.children(node));
        }
        let mut relationships: Vec<Relationship> = Vec::new();
        let mut links = HashMap::new();
        for old in named.into_iter().filter(|id| !id.is_empty()) {
            let Some(found) = slide.rels.iter().find(|r| r.id == old) else {
                continue;
            };
            if links.contains_key(old) {
                continue;
            }
            let id = format!("rId{}", relationships.len() + 1);
            links.insert(old.to_owned(), id.clone());
            relationships.push(Relationship {
                id,
                kind: found.kind.clone(),
                target: found.target.clone(),
            });
        }
        if !relationships.is_empty() {
            self.deck
                .package
                .set_relationships(Some(data), &relationships)?;
        }
        Ok(links)
    }
}

/// The data part the slide's draft names by `id`.
fn diagram_data_of(slide: &Part, id: &str) -> Result<PartName, PptxError> {
    slide
        .target(id)
        .cloned()
        .ok_or_else(|| PptxError::Unsupported("a diagram with no data".to_owned()))
}

/// Gives each link below `nodes` the id `links` has for it.
fn rename_links(
    doc: &mut XmlDoc,
    nodes: &[NodeId],
    links: &HashMap<String, String>,
) -> Result<(), PptxError> {
    let namespace = RELATIONSHIPS[usize::from(xml::is_strict(doc))];
    let mut open = nodes.to_vec();
    while let Some(node) = open.pop() {
        let held = doc.attr(node, Some(namespace), "id");
        if let Some(id) = held.and_then(|id| links.get(id)).cloned() {
            let name = Name {
                namespace: Some(namespace),
                prefix: "r",
                local: "id",
            };
            doc.set_attr(node, name, &id)?;
        }
        open.extend(doc.children(node));
    }
    Ok(())
}
