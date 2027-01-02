// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Equations in the edit session. An equation is one character of its
//! paragraph. In the file PowerPoint stores a shape that holds one as
//! alternate content: the shape itself, and a picture of it for programs that
//! know no equations. The session edits the shape alone and writes the pair,
//! with a new picture, when the deck is saved.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use kernkraft_drawing::{turn_of, turned};
use kernkraft_math::{from_linear, is_math, to_linear};
use kernkraft_opc::{Limits, Name, NodeId, Package, PartName, Relationship, Target, XmlDoc};
use kernkraft_scene::{Painter, PainterOptions, Rect};

use crate::deck::Part;
use crate::shapes;
use crate::xml;
use crate::SlideId;
use crate::{Deck, PptxError};

use super::body::{self, Body, ItemKind};
use super::{EditSession, TextPosition, TextTarget};

const COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const EQUATIONS: &str = "http://schemas.microsoft.com/office/drawing/2010/main";
/// Pixels to a point in a stand-in picture, and the most it may hold.
const SCALE: f64 = 3.0;
const MOST_PIXELS: f64 = 16.0e6;

/// The stand-in pictures of a slide: the shape's id, its picture and frame.
pub(super) type Pictures = BTreeMap<PartName, BTreeMap<u32, (Vec<u8>, Frame)>>;
pub(super) use kernkraft_drawing::Frame;

/// Whether `node` or anything inside it is an equation.
pub(crate) fn holds(doc: &XmlDoc, node: NodeId) -> bool {
    is_math(doc, node) || doc.children(node).any(|c| holds(doc, c))
}

fn compatible(doc: &XmlDoc, node: NodeId, local: &str) -> bool {
    let name = doc.name(node);
    name.local == local && name.namespace == Some(COMPATIBILITY)
}

/// Puts each shape stored as alternate content for the sake of an equation
/// back in its place in the tree, the picture left out.
pub(crate) fn unwrap(doc: &mut XmlDoc) -> Result<(), PptxError> {
    let Some(tree) = shapes::tree(doc) else {
        return Ok(());
    };
    unwrap_in(doc, tree)
}

fn unwrap_in(doc: &mut XmlDoc, tree: NodeId) -> Result<(), PptxError> {
    let children: Vec<NodeId> = doc.children(tree).collect();
    for child in children {
        if xml::local(doc, child) == "grpSp" {
            unwrap_in(doc, child)?;
            continue;
        }
        if !compatible(doc, child, "AlternateContent") {
            continue;
        }
        let Some(choice) = doc
            .children(child)
            .find(|&c| compatible(doc, c, "Choice") && holds(doc, c))
        else {
            continue;
        };
        let held: Vec<NodeId> = doc.children(choice).collect();
        for (at, shape) in (body::index_of(doc, tree, child)..).zip(held) {
            doc.move_to(shape, tree, at)?;
        }
        doc.remove(child)?;
    }
    Ok(())
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// The alternate content of one shape, its choice still empty: the fallback
/// is a picture of the shape, where one was painted.
fn alternate(
    strict: bool,
    id: u32,
    name: &str,
    picture: Option<(&str, &Frame)>,
) -> Result<XmlDoc, PptxError> {
    let base =
        |transitional: &str, other: &str| if strict { other } else { transitional }.to_owned();
    let p = base(
        "http://schemas.openxmlformats.org/presentationml/2006/main",
        "http://purl.oclc.org/ooxml/presentationml/main",
    );
    let a = base(
        "http://schemas.openxmlformats.org/drawingml/2006/main",
        "http://purl.oclc.org/ooxml/drawingml/main",
    );
    let r = super::RELATIONSHIPS[usize::from(strict)];
    let emu = |points: f64| (points * 12700.0).round() as i64;
    let place = picture.map_or_else(String::new, |(relation, frame)| {
        let turned = (frame.rotation * 60000.0).round() as i64;
        format!(
            "<a:xfrm rot=\"{turned}\"><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
             <a:blipFill><a:blip r:embed=\"{relation}\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>",
            emu(frame.rect.x),
            emu(frame.rect.y),
            emu(frame.rect.width),
            emu(frame.rect.height),
        )
    });
    let text = format!(
        "<mc:AlternateContent xmlns:mc=\"{COMPATIBILITY}\" xmlns:p=\"{p}\" xmlns:a=\"{a}\" xmlns:r=\"{r}\">\
         <mc:Choice xmlns:a14=\"{EQUATIONS}\" Requires=\"a14\"/>\
         <mc:Fallback><p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr>{place}</p:spPr></p:sp></mc:Fallback></mc:AlternateContent>",
        escaped(name)
    );
    Ok(XmlDoc::parse(
        Arc::from(text.into_bytes()),
        &Limits::default(),
    )?)
}

/// Stores the shapes of a slide that hold equations as alternate content,
/// their pictures added to `package` and related in `rels`.
pub(super) fn wrap(
    doc: &mut XmlDoc,
    part: &PartName,
    pictures: &Pictures,
    package: &mut Package,
    rels: &mut Vec<Relationship>,
) -> Result<(), PptxError> {
    let Some(tree) = shapes::tree(doc) else {
        return Ok(());
    };
    // What the part said when the deck was opened, for the fallbacks of
    // equations that are not painted again.
    let stored = match package.part(part) {
        Ok(bytes) => Some(Stored {
            doc: XmlDoc::parse(Arc::from(bytes.into_owned()), &Limits::default())?,
            rels: package.relationships(Some(part))?,
        }),
        Err(_) => None,
    };
    wrap_in(
        doc,
        tree,
        pictures.get(part),
        stored.as_ref(),
        package,
        rels,
    )
}

/// A slide part as it was read.
struct Stored {
    doc: XmlDoc,
    rels: Vec<Relationship>,
}

/// A node and what it holds as bytes, to tell whether two say the same.
fn serialised(doc: &XmlDoc, node: NodeId) -> Result<Vec<u8>, PptxError> {
    let mut holder = XmlDoc::parse(Arc::from(&b"<x/>"[..]), &Limits::default())?;
    let copy = holder.import(doc, node);
    let root = holder.root();
    holder.insert(root, 0, copy)?;
    Ok(holder.to_bytes())
}

/// Puts the stored alternate content of the shape `id` back in place of
/// `child`, fallback and all, where the shape still says what it said.
/// `false` where there is none or the shape has changed.
fn restore(
    doc: &mut XmlDoc,
    tree: NodeId,
    child: NodeId,
    id: u32,
    stored: &Stored,
    rels: &mut Vec<Relationship>,
) -> Result<bool, PptxError> {
    let mut open = vec![stored.doc.root()];
    let mut found = None;
    while let Some(node) = open.pop() {
        if compatible(&stored.doc, node, "AlternateContent") {
            let choice = stored
                .doc
                .children(node)
                .find(|&c| compatible(&stored.doc, c, "Choice") && holds(&stored.doc, c));
            let shape = choice.and_then(|c| {
                stored
                    .doc
                    .children(c)
                    .find(|&s| shapes::read(&stored.doc, s).is_some_and(|s| s.id == id))
            });
            if let Some(shape) = shape {
                found = Some((node, shape));
                break;
            }
        }
        open.extend(stored.doc.children(node));
    }
    let Some((content, shape)) = found else {
        return Ok(false);
    };
    if serialised(&stored.doc, shape)? != serialised(doc, child)? {
        return Ok(false);
    }
    let copy = doc.import(&stored.doc, content);
    let at = body::index_of(doc, tree, child);
    doc.insert(tree, at, copy)?;
    doc.remove(child)?;
    // The fallback's pictures were dropped as unnamed while it was apart.
    let mut open = vec![copy];
    while let Some(node) = open.pop() {
        open.extend(doc.children(node));
        for namespace in xml::RELATIONSHIPS {
            let Some(old) = doc.attr(node, Some(namespace), "embed").map(str::to_owned) else {
                continue;
            };
            let Some(wanted) = stored.rels.iter().find(|r| r.id == old) else {
                continue;
            };
            let mut relationship = wanted.clone();
            if rels
                .iter()
                .any(|r| r.id == old && r.target != relationship.target)
            {
                relationship.id = (1..)
                    .map(|n| format!("rIdEq{n}"))
                    .find(|id| rels.iter().all(|r| r.id != *id))
                    .unwrap_or_default();
                let embed = Name {
                    namespace: Some(namespace),
                    prefix: "r",
                    local: "embed",
                };
                doc.set_attr(node, embed, &relationship.id)?;
            }
            if rels.iter().all(|r| r.id != relationship.id) {
                rels.push(relationship);
            }
        }
    }
    Ok(true)
}

fn wrap_in(
    doc: &mut XmlDoc,
    tree: NodeId,
    pictures: Option<&BTreeMap<u32, (Vec<u8>, Frame)>>,
    stored: Option<&Stored>,
    package: &mut Package,
    rels: &mut Vec<Relationship>,
) -> Result<(), PptxError> {
    let children: Vec<NodeId> = doc.children(tree).collect();
    for child in children {
        let Some(shape) = shapes::read(doc, child) else {
            continue;
        };
        if shape.kind == shapes::ShapeKind::Group {
            wrap_in(doc, child, pictures, stored, package, rels)?;
            continue;
        }
        if !holds(doc, child) {
            continue;
        }
        let strict = xml::is_strict(doc);
        let picture = pictures.and_then(|p| p.get(&shape.id));
        if let (None, Some(stored)) = (picture, stored) {
            if restore(doc, tree, child, shape.id, stored, rels)? {
                continue;
            }
        }
        let relation = match picture {
            Some((png, _)) => {
                let name = unused_media(package)?;
                package.set_part(name.clone(), "image/png", png.clone())?;
                let base = super::RELATIONSHIPS[usize::from(strict)];
                let id = (1..)
                    .map(|n| format!("rIdEq{n}"))
                    .find(|id| rels.iter().all(|r| r.id != *id))
                    .unwrap_or_default();
                rels.push(Relationship {
                    id: id.clone(),
                    kind: format!("{base}/image"),
                    target: Target::Part(name),
                });
                Some(id)
            }
            None => None,
        };
        let held = relation.as_deref().zip(picture.map(|p| &p.1));
        let source = alternate(strict, shape.id, &shape.name, held)?;
        let content = doc.import(&source, source.root());
        let at = body::index_of(doc, tree, child);
        doc.insert(tree, at, content)?;
        let choice = doc.children(content).next();
        if let Some(choice) = choice {
            doc.move_to(child, choice, 0)?;
        }
    }
    Ok(())
}

pub(super) fn unused_media(package: &Package) -> Result<PartName, PptxError> {
    let mut number = 1usize;
    loop {
        let name = PartName::new(&format!("/ppt/media/image{number}.png"))?;
        // Every name ending in `png` has a type: it is a part that is asked
        // for here.
        if package.parts().all(|p| *p != name) {
            return Ok(name);
        }
        number += 1;
    }
}

impl EditSession {
    /// The equation that starts at `at`, in the typed form, and whether it
    /// stands on a line of its own.
    pub fn equation(
        &self,
        target: TextTarget,
        at: TextPosition,
    ) -> Result<Option<(String, bool)>, PptxError> {
        let part = self.deck.part(self.deck.slide_part(target.slide)?)?;
        let mut doc = part.doc.clone();
        let (node, _) = super::locate(&mut doc, target, true)?;
        let fields = self.deck.fields(target.slide)?;
        let body = super::body_at(&mut doc, node, &fields);
        let paragraph = body.paragraph(at.paragraph)?;
        let Some(element) = body.equation_at(paragraph, at.offset) else {
            return Ok(None);
        };
        let read = kernkraft_math::read(body.doc, element);
        let typed: Vec<String> = read.equations.iter().map(|e| to_linear(&e.nodes)).collect();
        Ok(Some((typed.join("\n"), read.display)))
    }

    /// Paints the stand-in pictures of the shapes that hold equations on the
    /// slides this session changed.
    pub(super) fn stand_ins(&mut self) -> Result<Pictures, PptxError> {
        let changed: Vec<(SlideId, Arc<Part>)> = self
            .deck
            .pages()
            .filter_map(|(id, name)| {
                let part = self.deck.edited().find(|p| p.name == *name)?;
                holds(&part.doc, part.doc.root())
                    .then(|| self.deck.part(name).ok())
                    .flatten()
                    .map(|part| (id, part))
            })
            .collect();
        let mut out = Pictures::new();
        if changed.is_empty() {
            return Ok(out);
        }
        let mut painter = painter();
        for (slide, part) in changed {
            let Some(tree) = shapes::tree(&part.doc) else {
                continue;
            };
            let holding: Vec<u32> = shapes::children(&part.doc, tree)
                .into_iter()
                .filter(|s| s.kind != shapes::ShapeKind::Group && holds(&part.doc, s.node))
                .map(|s| s.id)
                .collect();
            if holding.is_empty() {
                continue;
            }
            let drawing = self.deck.layers(slide)?;
            for id in holding {
                let target = TextTarget {
                    slide,
                    shape: id,
                    cell: None,
                };
                let Some(frame) = self.deck.top_frame(target)? else {
                    continue;
                };
                let layer = Deck::layer_of(id);
                let Some(layer) = drawing.layers.iter().find(|l| l.scene.id.0 == layer) else {
                    continue;
                };
                // A layer is drawn upright, for the app to turn. The picture
                // is painted as the shape stands, so it takes the box around
                // it and is not turned again.
                let steps = turned(layer.scene.steps.clone(), &turn_of(&frame));
                let shown = kernkraft_scene::Layer::new(layer.scene.id, steps).map_err(|e| {
                    PptxError::Unsupported(format!("painting a stored picture: {e}"))
                })?;
                let frame = Frame {
                    rect: around(frame.rect, frame.rotation),
                    rotation: 0.0,
                    flip_horizontal: false,
                    flip_vertical: false,
                };
                let picture = painted(&mut painter, &shown, frame.rect)?;
                out.entry(part.name.clone())
                    .or_default()
                    .insert(id, (picture, frame));
            }
        }
        Ok(out)
    }
}

/// A painter for the pictures a file keeps. A state folder that cannot be
/// made keeps it on the CPU, which paints alike everywhere.
pub(super) fn painter() -> Painter {
    Painter::new(PainterOptions {
        state_dir: PathBuf::from("/dev/null/painter"),
        cache_bytes: 32 << 20,
        allow_software_gpu: false,
    })
}

/// The upright box around `rect` turned by `degrees` about its middle.
fn around(rect: Rect, degrees: f64) -> Rect {
    let (sine, cosine) = degrees.to_radians().sin_cos();
    let width = rect.width * cosine.abs() + rect.height * sine.abs();
    let height = rect.width * sine.abs() + rect.height * cosine.abs();
    Rect {
        x: rect.x + (rect.width - width) / 2.0,
        y: rect.y + (rect.height - height) / 2.0,
        width,
        height,
    }
}

/// The part of `layer` inside `frame`, as a PNG the size of the frame.
pub(super) fn painted(
    painter: &mut Painter,
    layer: &kernkraft_scene::Layer,
    frame: Rect,
) -> Result<Vec<u8>, PptxError> {
    let area = frame.width.max(1.0) * frame.height.max(1.0);
    let scale = SCALE.min((MOST_PIXELS / area).sqrt());
    let width = (frame.width * scale).round().max(1.0) as u32;
    let height = (frame.height * scale).round().max(1.0) as u32;
    let mut pixels = kernkraft_scene::Pixels::default();
    painter
        .paint(
            std::slice::from_ref(layer),
            scale,
            Some(frame),
            &mut pixels,
            &kernkraft_fs::NoProgress,
        )
        .map_err(|e| PptxError::Unsupported(format!("painting a stored picture: {e}")))?;
    let mut whole = image::RgbaImage::new(width, height);
    let left = pixels.left - (frame.x * scale).round() as i64;
    let top = pixels.top - (frame.y * scale).round() as i64;
    let rows = pixels.data.chunks_exact(pixels.width.max(1) as usize * 4);
    for (row, line) in rows.enumerate() {
        for (column, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
            let x = u32::try_from(left + column as i64);
            let y = u32::try_from(top + row as i64);
            let (Ok(x), Ok(y)) = (x, y) else {
                continue;
            };
            if x >= width || y >= height {
                continue;
            }
            // Painted with its alpha multiplied in, which a PNG leaves out.
            let alpha = pixel[3];
            let plain = |c: u8| {
                (u16::from(c) * 255)
                    .checked_div(u16::from(alpha))
                    .map_or(0, |c| c.min(255) as u8)
            };
            let out = [plain(pixel[0]), plain(pixel[1]), plain(pixel[2]), alpha];
            whole.put_pixel(x, y, image::Rgba(out));
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    whole
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| PptxError::Unsupported(format!("writing a stored picture: {e}")))?;
    Ok(png.into_inner())
}

impl Body<'_> {
    /// The equation element of the item that starts at `offset`.
    pub(super) fn equation_at(&self, paragraph: NodeId, offset: usize) -> Option<NodeId> {
        let item = self
            .items(paragraph)
            .into_iter()
            .find(|i| i.kind == ItemKind::Math && i.start == offset)?;
        self.equation_in(item.node)
    }

    fn equation_in(&self, node: NodeId) -> Option<NodeId> {
        if is_math(self.doc, node) {
            return Some(node);
        }
        kernkraft_drawing::alternate_children(self.doc, node, &[])
            .into_iter()
            .chain(self.doc.children(node))
            .find_map(|c| self.equation_in(c))
    }

    /// Puts the equation typed as `linear` at `offset`: in the place of the
    /// one that starts there where `replace`, which keeps what of it was not
    /// edited. Gives the offset after it.
    pub(super) fn set_equation(
        &mut self,
        paragraph: NodeId,
        offset: usize,
        linear: &str,
        display: bool,
        replace: bool,
    ) -> Result<usize, PptxError> {
        let nodes = from_linear(linear).map_err(|e| PptxError::BadValue(e.to_string()))?;
        let strict = xml::is_strict(self.doc);
        let old = if replace {
            Some(
                self.items(paragraph)
                    .into_iter()
                    .find(|i| i.kind == ItemKind::Math && i.start == offset)
                    .ok_or(PptxError::BadPosition)?,
            )
        } else {
            None
        };
        let element = old.and_then(|i| self.equation_in(i.node));
        let like = if old.is_none() {
            let (source, _) = self.style_before(paragraph, offset)?;
            source
        } else {
            None
        };
        let new = kernkraft_math::write(self.doc, &nodes, display, strict, element, like)?;
        let at = match old {
            Some(old) => {
                let at = body::index_of(self.doc, paragraph, old.node);
                self.doc.remove(old.node)?;
                at
            }
            None => self.split_at(paragraph, offset)?,
        };
        self.doc.insert(paragraph, at, new)?;
        Ok(offset + kernkraft_typeset::paragraph::OBJECT.len_utf8())
    }
}
