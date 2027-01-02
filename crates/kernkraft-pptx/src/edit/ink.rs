// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Ink drawn and erased. A stroke is a content part of its own, stored with a
//! picture for programs that know no ink (MS-ODRAWXML 2.1.4). An object whose
//! strokes or size changed has that picture painted anew when the deck is
//! saved.

use std::collections::HashMap;

use kernkraft_drawing::{turn_of, turned, Frame};
use kernkraft_opc::{Name, NodeId, Package, PartName, Relationship, Target, XmlDoc};
use kernkraft_scene::{LayerId, Painter, Rect, Transform};

use crate::deck::{Part, SlideId};
use crate::draw::ink_steps;
use crate::ink::{self, InkObject, InkPoint, InkStroke, Trace, INK_TYPE};
use crate::parts;
use crate::shapes::{self, ShapeKind};
use crate::xml;
use crate::{Deck, PptxError};

use super::equation::{self, painted};
use super::objects::{apply, emu, Found, Tree};
use super::{relate, Changed, Drafts, EditSession, RELATIONSHIPS};

const COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const EXTENSIONS_2010: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";

/// A straight piece of the eraser's path.
type Segment = ((f64, f64), (f64, f64));

/// The pieces left of one trace, each a list of samples.
struct Retrace {
    node: NodeId,
    whole: Vec<bool>,
    pieces: Vec<Vec<Vec<f64>>>,
}

/// The pen of a new stroke.
pub(super) struct Pen<'a> {
    pub colour: &'a str,
    pub width: f64,
    pub highlighter: bool,
}

fn compatible(doc: &XmlDoc, node: NodeId, local: &str) -> bool {
    let name = doc.name(node);
    name.local == local && name.namespace == Some(COMPATIBILITY)
}

/// The content part inside alternate content that holds ink, and the picture
/// that stands for it.
pub(super) fn wrapped_ink(doc: &XmlDoc, node: NodeId) -> Option<(NodeId, Option<NodeId>)> {
    if !compatible(doc, node, "AlternateContent") {
        return None;
    }
    let part = doc
        .children(node)
        .filter(|&c| compatible(doc, c, "Choice"))
        .find_map(|choice| {
            doc.children(choice)
                .find(|&c| xml::local(doc, c) == "contentPart")
        })?;
    let fallback = doc
        .children(node)
        .find(|&c| compatible(doc, c, "Fallback"))
        .and_then(|f| doc.children(f).next());
    Some((part, fallback))
}

/// The element of a fallback picture that names its image.
fn blip(doc: &XmlDoc, fallback: NodeId) -> Option<NodeId> {
    let fill = xml::child(doc, fallback, "blipFill")?;
    xml::a_child(doc, fill, "blip")
}

/// Marks the picture of an ink object as showing what is no longer there.
pub(super) fn outdate(doc: &mut XmlDoc, fallback: NodeId) -> Result<(), PptxError> {
    let Some(blip) = blip(doc, fallback) else {
        return Ok(());
    };
    let namespace = RELATIONSHIPS[usize::from(xml::is_strict(doc))];
    let name = Name {
        namespace: Some(namespace),
        prefix: "r",
        local: "embed",
    };
    Ok(doc.set_attr(blip, name, "")?)
}

fn outdated(doc: &XmlDoc, fallback: NodeId) -> bool {
    let namespace = RELATIONSHIPS[usize::from(xml::is_strict(doc))];
    blip(doc, fallback).and_then(|b| doc.attr(b, Some(namespace), "embed")) == Some("")
}

/// The traces of an ink object with their places on the slide, one list for
/// each trace.
fn on_slide(traces: &[Trace], frame: Frame) -> Vec<Vec<(f64, f64)>> {
    let Some(extent) = ink::extent(traces) else {
        return Vec::new();
    };
    let (sx, sy) = (
        frame.rect.width / extent.width,
        frame.rect.height / extent.height,
    );
    traces
        .iter()
        .map(|trace| {
            trace
                .samples
                .iter()
                .map(|sample| {
                    let (x, y) = trace.place(sample);
                    apply(frame, ((x - extent.x) * sx, (y - extent.y) * sy))
                })
                .collect()
        })
        .collect()
}

/// The content part node of an ink object the tree gives.
fn content_of(doc: &XmlDoc, found: &Found) -> NodeId {
    wrapped_ink(doc, found.shape.node).map_or(found.shape.node, |w| w.0)
}

/// The ink part a content part names, and its traces.
fn ink_of(
    deck: &Deck,
    part: &Part,
    doc: &XmlDoc,
    content: NodeId,
) -> Result<(Part, Vec<Trace>), PptxError> {
    let target = xml::related(doc, content, "id")
        .and_then(|id| part.target(id))
        .ok_or_else(|| PptxError::BadValue("ink with no part".to_owned()))?;
    let found = parts::current(&deck.package, &deck.edited, target, &deck.options.limits)?;
    let traces = ink::read(&found.doc)?;
    Ok((found, traces))
}

impl Deck {
    /// The strokes of each ink object of a slide, where they stand.
    pub fn ink(&self, slide: SlideId) -> Result<Vec<InkObject>, PptxError> {
        let part = self.part(self.slide_part(slide)?)?;
        let mut doc = part.doc.clone();
        let Some(root) = shapes::tree(&doc) else {
            return Ok(Vec::new());
        };
        let inherited = HashMap::new();
        let tree = Tree {
            doc: &mut doc,
            root,
            inherited: &inherited,
        };
        let mut out = Vec::new();
        for found in tree.all() {
            if found.shape.kind != ShapeKind::ContentPart {
                continue;
            }
            let Ok(frame) = tree.placed(&found) else {
                continue;
            };
            let Ok((_, traces)) = ink_of(self, &part, tree.doc, content_of(tree.doc, &found))
            else {
                continue;
            };
            let strokes = traces
                .iter()
                .zip(on_slide(&traces, frame))
                .map(|(trace, places)| InkStroke {
                    points: places
                        .into_iter()
                        .zip(&trace.samples)
                        .map(|((x, y), sample)| InkPoint {
                            x,
                            y,
                            pressure: trace.pressure(sample),
                        })
                        .collect(),
                    colour: trace.brush.colour.map(|c| format!("{c:02X}")).concat(),
                    width: trace.brush.width,
                    highlighter: trace.brush.highlighter,
                })
                .collect();
            out.push(InkObject {
                shape: found.shape.id,
                strokes,
            });
        }
        Ok(out)
    }
}

/// How near the two places of the eraser's path and a line come: the parts of
/// the line from `a` to `b` within `radius` of the segment, as shares of it.
/// The distance from a place to a segment is convex, so they are one stretch.
fn within(a: (f64, f64), b: (f64, f64), segment: Segment, radius: f64) -> Option<(f64, f64)> {
    let distance = |t: f64| {
        let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        to_segment(p, segment)
    };
    let (mut low, mut high) = (0.0f64, 1.0f64);
    for _ in 0..HALVINGS {
        let (left, right) = (low + (high - low) / 3.0, high - (high - low) / 3.0);
        if distance(left) <= distance(right) {
            high = right;
        } else {
            low = left;
        }
    }
    let nearest = (low + high) / 2.0;
    if distance(nearest) > radius {
        return None;
    }
    let edge = |mut outside: f64, mut inside: f64| {
        if distance(outside) <= radius {
            return outside;
        }
        for _ in 0..HALVINGS {
            let middle = (outside + inside) / 2.0;
            if distance(middle) <= radius {
                inside = middle;
            } else {
                outside = middle;
            }
        }
        inside
    };
    Some((edge(0.0, nearest), edge(1.0, nearest)))
}

/// Enough halvings to find a place on any line to less than the precision of
/// its numbers.
const HALVINGS: u32 = 64;

fn to_segment(p: (f64, f64), (a, b): Segment) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dy * t)
}

fn mix(a: &[f64], b: &[f64], t: f64) -> Vec<f64> {
    a.iter().zip(b).map(|(&a, &b)| a + (b - a) * t).collect()
}

/// Shares of a line this short are not worth a piece.
const SLIVER: f64 = 1e-6;

/// What is left of a trace once the eraser has passed, `None` where nothing
/// of it was touched.
fn erased(
    samples: &[Vec<f64>],
    places: &[(f64, f64)],
    path: &[Segment],
    radius: f64,
) -> Option<Vec<Vec<Vec<f64>>>> {
    let touched = |place: (f64, f64)| path.iter().any(|&s| to_segment(place, s) <= radius);
    if places.len() == 1 {
        return touched(places[0]).then(Vec::new);
    }
    let mut pieces: Vec<Vec<Vec<f64>>> = vec![Vec::new()];
    let mut any = false;
    for (at, pair) in places.windows(2).enumerate() {
        let mut gone: Vec<(f64, f64)> = path
            .iter()
            .filter_map(|&s| within(pair[0], pair[1], s, radius))
            .collect();
        any |= !gone.is_empty();
        gone.sort_by(|a, b| a.0.total_cmp(&b.0));
        gone.push((1.0, 1.0));
        let (from, to) = (&samples[at], &samples[at + 1]);
        let mut reached = 0.0f64;
        for (start, end) in gone {
            if start - reached > SLIVER {
                let piece = pieces.last_mut()?;
                if piece.is_empty() {
                    piece.push(mix(from, to, reached));
                }
                piece.push(mix(from, to, start));
            }
            if end > reached {
                reached = end;
                if start < 1.0 && pieces.last().is_some_and(|p| !p.is_empty()) {
                    pieces.push(Vec::new());
                }
            }
        }
    }
    pieces.retain(|p| !p.is_empty());
    any.then_some(pieces)
}

/// `doc` with each trace named replaced by one trace for each of its pieces.
fn retraced(doc: &XmlDoc, changes: &[Retrace]) -> Result<XmlDoc, PptxError> {
    let mut out = doc.clone();
    let mut parents = Vec::new();
    let mut open = vec![out.root()];
    while let Some(node) = open.pop() {
        for child in out.children(node) {
            parents.push((child, node));
            open.push(child);
        }
    }
    for Retrace {
        node,
        whole,
        pieces,
    } in changes
    {
        let Some(&(_, parent)) = parents.iter().find(|p| p.0 == *node) else {
            return Err(PptxError::BadPosition);
        };
        let at = out
            .children(parent)
            .position(|c| c == *node)
            .ok_or(PptxError::BadPosition)?;
        for (number, piece) in pieces.iter().enumerate() {
            let copy = out.import(doc, *node);
            // Only one piece keeps the trace's own name.
            if number > 0 {
                out.remove_attr(copy, Some("http://www.w3.org/XML/1998/namespace"), "id");
            }
            out.set_text(copy, &ink::written(piece, whole))?;
            out.insert(parent, at + number, copy)?;
        }
        out.remove(*node)?;
    }
    out.sweep();
    Ok(out)
}

fn checked(path: &[(f64, f64)], radius: f64) -> Result<Vec<Segment>, PptxError> {
    let finite = path.iter().all(|p| p.0.is_finite() && p.1.is_finite());
    if path.is_empty() || !finite || !(radius.is_finite() && radius > 0.0) {
        return Err(PptxError::BadValue(
            "an eraser with no path or size".to_owned(),
        ));
    }
    if path.len() == 1 {
        return Ok(vec![(path[0], path[0])]);
    }
    Ok(path.windows(2).map(|p| (p[0], p[1])).collect())
}

/// The frame that holds the pieces left of an object, where `frame` held all
/// of it: the same scale, turn and mirroring.
fn kept_frame(before: Rect, after: Rect, frame: Frame) -> Frame {
    let (sx, sy) = (
        frame.rect.width / before.width,
        frame.rect.height / before.height,
    );
    let local = Rect {
        x: (after.x - before.x) * sx,
        y: (after.y - before.y) * sy,
        width: after.width * sx,
        height: after.height * sy,
    };
    // Turned about the old middle, the new middle stands here.
    let (cx, cy) = apply(
        frame,
        (local.x + local.width / 2.0, local.y + local.height / 2.0),
    );
    Frame {
        rect: Rect {
            x: cx - local.width / 2.0,
            y: cy - local.height / 2.0,
            width: local.width,
            height: local.height,
        },
        ..frame
    }
}

/// One object the eraser reached.
struct Reached {
    found: Found,
    /// The content part's relationship id, ink part and new frame.
    ink: PartName,
    left: Option<(XmlDoc, Frame)>,
}

impl EditSession {
    /// Puts a new ink part in the package and relates the slide's draft to it.
    fn new_ink(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        bytes: Vec<u8>,
    ) -> Result<String, PptxError> {
        let name = self.deck.free_name("/ppt/ink/ink1.xml")?;
        self.deck.package.set_part(name.clone(), INK_TYPE, bytes)?;
        let part = self.drafted(drafts, slide)?;
        let base = RELATIONSHIPS[usize::from(xml::is_strict(&part.doc))];
        Ok(relate(
            part,
            format!("{base}/customXml"),
            Target::Part(name),
        ))
    }

    pub(super) fn add_stroke(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        points: &[InkPoint],
        pen: Pen<'_>,
    ) -> Result<(), PptxError> {
        let least = |pick: fn(&InkPoint) -> f64| points.iter().map(pick).fold(f64::MAX, f64::min);
        let origin = (least(|p| p.x), least(|p| p.y));
        let local: Vec<InkPoint> = points
            .iter()
            .map(|p| InkPoint {
                x: p.x - origin.0,
                y: p.y - origin.1,
                pressure: p.pressure,
            })
            .collect();
        let (bytes, size) = ink::new_file(&local, pen.colour, pen.width, pen.highlighter)?;
        let relationship = self.new_ink(drafts, slide, bytes)?;
        let mut made = 0;
        self.on_tree(drafts, changed, slide, |tree| {
            let (id, name) = tree.next("Ink");
            let place = format!(
                "<a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/>",
                emu(origin.0),
                emu(origin.1),
                emu(size.0),
                emu(size.1)
            );
            let node = tree.build_one(&format!(
                "<mc:AlternateContent xmlns:mc=\"{COMPATIBILITY}\">\
                 <mc:Choice xmlns:p14=\"{EXTENSIONS_2010}\" Requires=\"p14\">\
                 <p:contentPart p14:bwMode=\"auto\" r:id=\"{relationship}\"><p14:nvContentPartPr>\
                 <p14:cNvPr id=\"{id}\" name=\"{name}\"/><p14:cNvContentPartPr/><p14:nvPr/></p14:nvContentPartPr>\
                 <p14:xfrm>{place}</p14:xfrm></p:contentPart></mc:Choice>\
                 <mc:Fallback><p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>\
                 <p:blipFill><a:blip r:embed=\"\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
                 <p:spPr><a:xfrm>{place}</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>\
                 </mc:Fallback></mc:AlternateContent>"
            ))?;
            let at = tree
                .doc
                .children(tree.root)
                .position(|c| xml::local(tree.doc, c) == "extLst")
                .unwrap_or_else(|| tree.doc.children(tree.root).count());
            tree.doc.insert(tree.root, at, node)?;
            made = id;
            Ok(vec![id])
        })?;
        changed.shapes.push(made);
        Ok(())
    }

    pub(super) fn erase_strokes(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        path: &[(f64, f64)],
        radius: f64,
        whole: bool,
    ) -> Result<(), PptxError> {
        let path = checked(path, radius)?;
        let part = Part::clone(self.drafted(drafts, slide)?);
        let mut doc = part.doc.clone();
        let inherited = HashMap::new();
        let root = shapes::tree(&doc).ok_or(PptxError::BadPosition)?;
        let tree = Tree {
            doc: &mut doc,
            root,
            inherited: &inherited,
        };
        let mut reached = Vec::new();
        for found in tree.all() {
            if found.shape.kind != ShapeKind::ContentPart {
                continue;
            }
            let Ok(frame) = tree.placed(&found) else {
                continue;
            };
            let content = content_of(tree.doc, &found);
            // Ink that cannot be read cannot be touched: the slide says why.
            let Ok((ink_part, traces)) = ink_of(&self.deck, &part, tree.doc, content) else {
                continue;
            };
            let mut changes = Vec::new();
            let mut left = Vec::new();
            for (trace, places) in traces.iter().zip(on_slide(&traces, frame)) {
                let pieces = erased(&trace.samples, &places, &path, radius).map(|pieces| {
                    if whole {
                        Vec::new()
                    } else {
                        pieces
                    }
                });
                match &pieces {
                    Some(pieces) => left.extend(pieces.iter().map(|samples| Trace {
                        samples: samples.clone(),
                        ..trace.clone()
                    })),
                    None => left.push(trace.clone()),
                }
                if let Some(pieces) = pieces {
                    changes.push(Retrace {
                        node: trace.node,
                        whole: trace.whole.clone(),
                        pieces,
                    });
                }
            }
            if changes.is_empty() {
                continue;
            }
            let left = match (ink::extent(&traces), ink::extent(&left)) {
                (Some(before), Some(after)) => Some((
                    retraced(&ink_part.doc, &changes)?,
                    kept_frame(before, after, frame),
                )),
                _ => None,
            };
            reached.push(Reached {
                found,
                ink: ink_part.name,
                left,
            });
        }
        let mut gone = Vec::new();
        for one in reached {
            let Some((ink_doc, frame)) = one.left else {
                gone.push(one.found.shape.id);
                continue;
            };
            // A copy of the slide may show the same part, and undo wants the
            // strokes as they were: what is left is a part of its own.
            let name = self.deck.free_name(one.ink.as_str())?;
            self.deck
                .package
                .set_part(name.clone(), INK_TYPE, ink_doc.to_bytes())?;
            let part = self.drafted(drafts, slide)?;
            let base = RELATIONSHIPS[usize::from(xml::is_strict(&part.doc))];
            let relationship = relate(part, format!("{base}/customXml"), Target::Part(name));
            self.on_tree(drafts, changed, slide, |tree| {
                let found = tree.find(one.found.shape.id)?;
                let content = content_of(tree.doc, &found);
                let name = Name {
                    namespace: Some(base),
                    prefix: "r",
                    local: "id",
                };
                tree.doc.set_attr(content, name, &relationship)?;
                if let Some((_, Some(fallback))) = wrapped_ink(tree.doc, found.shape.node) {
                    outdate(tree.doc, fallback)?;
                }
                tree.place(&found, frame)?;
                Ok(vec![found.top])
            })?;
        }
        if !gone.is_empty() {
            self.on_tree(drafts, changed, slide, |tree| {
                let mut tops = Vec::new();
                for &id in &gone {
                    tops.push(tree.find(id)?.top);
                }
                tops.extend(tree.delete(&gone)?);
                Ok(tops)
            })?;
        }
        Ok(())
    }

    /// Paints the pictures of the ink objects of `doc` that show what is no
    /// longer there, adds them to `package` and relates them in `rels`.
    pub(super) fn ink_pictures(
        &self,
        part: &Part,
        doc: &mut XmlDoc,
        package: &mut Package,
        rels: &mut Vec<Relationship>,
        painter: &mut Option<Painter>,
    ) -> Result<(), PptxError> {
        let Some(root) = shapes::tree(doc) else {
            return Ok(());
        };
        let inherited = HashMap::new();
        let mut tree = Tree {
            doc,
            root,
            inherited: &inherited,
        };
        for found in tree.all() {
            let Some((content, Some(fallback))) = wrapped_ink(tree.doc, found.shape.node) else {
                continue;
            };
            if !outdated(tree.doc, fallback) {
                continue;
            }
            let frame = tree.placed(&found)?;
            // The relationship ids are those of the draft the save writes.
            let related = Part {
                name: part.name.clone(),
                doc: XmlDoc::clone(tree.doc),
                rels: rels.clone(),
            };
            let (_, traces) = ink_of(&self.deck, &related, tree.doc, content)?;
            let size = Rect {
                x: 0.0,
                y: 0.0,
                ..frame.rect
            };
            let placed = Transform {
                x0: frame.rect.x,
                y0: frame.rect.y,
                ..Transform::default()
            };
            let steps = turned(ink_steps(&traces, size), &placed);
            let steps = turned(steps, &turn_of(&frame));
            let layer = kernkraft_scene::Layer::new(LayerId(0), steps)
                .map_err(|e| PptxError::Unsupported(format!("painting ink: {e}")))?;
            let bounds = layer.bounds;
            if bounds.width <= 0.0 || bounds.height <= 0.0 {
                continue;
            }
            let picture = painted(
                painter.get_or_insert_with(equation::painter),
                &layer,
                bounds,
            )?;
            let name = equation::unused_media(package)?;
            package.set_part(name.clone(), "image/png", picture)?;
            let namespace = RELATIONSHIPS[usize::from(xml::is_strict(tree.doc))];
            let id = (1..)
                .map(|n| format!("rIdInk{n}"))
                .find(|id| rels.iter().all(|r| r.id != *id))
                .unwrap_or_default();
            rels.push(Relationship {
                id: id.clone(),
                kind: format!("{namespace}/image"),
                target: Target::Part(name),
            });
            if let Some(blip) = blip(tree.doc, fallback) {
                let embed = Name {
                    namespace: Some(namespace),
                    prefix: "r",
                    local: "embed",
                };
                tree.doc.set_attr(blip, embed, &id)?;
            }
            // The picture takes what the strokes cover, in the space of the
            // group the object may stand in.
            let mut target = Found {
                shape: found.shape.clone(),
                ..found.clone()
            };
            target.shape.node = fallback;
            target.shape.kind = ShapeKind::Picture;
            tree.place(&target, Frame::upright(bounds))?;
        }
        Ok(())
    }
}

/// Whether a relationship leads to an ink part.
pub(super) fn leads_to_ink(package: &Package, relationship: &Relationship) -> bool {
    matches!(&relationship.target, Target::Part(to) if package.content_type(to) == Some(INK_TYPE))
}
