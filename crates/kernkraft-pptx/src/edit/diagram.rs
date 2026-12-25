// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing SmartArt on a slide (ECMA-376 Part 1, 21.4). The data part is
//! edited, and the drawing PowerPoint keeps of the diagram (MS-ODRAWXML) is
//! laid out again from the definition and stored as a new part, so that undo
//! finds the old one where it was.

use kernkraft_diagram::edit::{self, Item, Place};
use kernkraft_diagram::LayoutDefinition;
use kernkraft_drawing::Frame;
use kernkraft_opc::{NodeId, PartName, Target};
use serde::Serialize;

use super::{Changed, Drafts, EditSession};
use crate::deck::{Part, SlideId};
use crate::draw::DiagramParts;
use crate::shapes::{self, ShapeKind};
use crate::xml;
use crate::{Deck, PptxError};

/// The relationship type of a stored drawing (MS-ODRAWXML).
const DRAWING_KIND: &str = "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing";
const DRAWING_CONTENT: &str = "application/vnd.ms-office.drawingml.diagramDrawing+xml";
const DRAWING_NAME: &str = "/ppt/diagrams/drawing1.xml";

/// An edit of one diagram. Items are named by the ids [`EditSession::diagram`]
/// gives.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DiagramOp {
    /// A new item after, before or below `near`, or last of the top items.
    AddPoint {
        near: Option<String>,
        place: Place,
        text: String,
    },
    /// Takes an item out; its own items take its place.
    RemovePoint {
        point: String,
    },
    /// Moves an item up a level, after the one it was below.
    Promote {
        point: String,
    },
    /// Moves an item down a level, below the one before it.
    Demote {
        point: String,
    },
    /// Moves an item `by` places among those beside it.
    MovePoint {
        point: String,
        by: i32,
    },
    SetText {
        point: String,
        text: String,
    },
    /// Turns the diagram from left to right to right to left, or back.
    Reverse,
}

impl DiagramOp {
    pub(super) fn name(&self) -> &'static str {
        match self {
            DiagramOp::AddPoint { .. } => "addDiagramItem",
            DiagramOp::RemovePoint { .. } => "removeDiagramItem",
            DiagramOp::Promote { .. } => "promoteDiagramItem",
            DiagramOp::Demote { .. } => "demoteDiagramItem",
            DiagramOp::MovePoint { .. } => "moveDiagramItem",
            DiagramOp::SetText { .. } => "diagramText",
            DiagramOp::Reverse => "reverseDiagram",
        }
    }
}

/// A diagram as its text pane and menus show it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagramData {
    /// The `uniqueId` of the layout definition.
    pub layout: String,
    pub colours: Option<String>,
    pub style: Option<String>,
    /// Whether it runs right to left.
    pub reversed: bool,
    pub items: Vec<Item>,
}

/// The parts of one diagram on a slide.
struct OnSlide {
    top: u32,
    size: Frame,
    data: PartName,
    layout: PartName,
    style: Option<PartName>,
    colours: Option<PartName>,
}

/// The diagram the frame `shape` of `slide` shows.
fn diagram_of(slide: &Part, shape: u32) -> Result<OnSlide, PptxError> {
    let doc = &slide.doc;
    let tree = shapes::tree(doc).ok_or(PptxError::NoShape(shape))?;
    let (node, top) = shapes::find_shown(doc, tree, shape).ok_or(PptxError::NoShape(shape))?;
    let not = || PptxError::Unsupported("a shape that is not a diagram".to_owned());
    let ids: NodeId = xml::a_child(doc, node, "graphic")
        .and_then(|g| xml::a_child(doc, g, "graphicData"))
        .and_then(|d| doc.children(d).find(|&c| xml::local(doc, c) == "relIds"))
        .ok_or_else(not)?;
    let target = |name: &str| {
        xml::related(doc, ids, name)
            .and_then(|id| slide.target(id))
            .cloned()
    };
    let size = xml::child(doc, node, "xfrm")
        .and_then(|x| shapes::frame(doc, x))
        .ok_or_else(|| PptxError::Unsupported("a diagram with no size".to_owned()))?;
    Ok(OnSlide {
        top,
        size,
        data: target("dm").ok_or_else(not)?,
        layout: target("lo")
            .ok_or_else(|| PptxError::Unsupported("a diagram with no layout".to_owned()))?,
        style: target("qs"),
        colours: target("cs"),
    })
}

fn refused(error: kernkraft_diagram::DiagramError) -> PptxError {
    PptxError::Unsupported(format!("SmartArt: {error}"))
}

/// The diagrams of a slide with the size of each, those in groups included.
pub(super) fn sizes(slide: &Part) -> Vec<(u32, (f64, f64))> {
    fn walk(slide: &Part, tree: NodeId, out: &mut Vec<(u32, (f64, f64))>) {
        for shape in shapes::children(&slide.doc, tree) {
            match shape.kind {
                ShapeKind::Group => walk(slide, shape.node, out),
                ShapeKind::Frame => {
                    if let Ok(on) = diagram_of(slide, shape.id) {
                        out.push((shape.id, (on.size.rect.width, on.size.rect.height)));
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if let Some(tree) = shapes::tree(&slide.doc) {
        walk(slide, tree, &mut out);
    }
    out
}

impl EditSession {
    /// Lays out anew each diagram of `slide` whose size is no longer that in
    /// `before`. One that cannot be laid out keeps its drawing, which is
    /// reported.
    pub(super) fn redraw_resized(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        before: &[(u32, (f64, f64))],
    ) -> Result<(), PptxError> {
        for (shape, size) in sizes(self.drafted(drafts, slide)?) {
            if before.iter().any(|&(id, was)| id == shape && was != size) {
                match self.redraw_diagram(drafts, slide, shape) {
                    Err(PptxError::Unsupported(why)) => self.deck.report(slide, why),
                    other => other?,
                }
            }
        }
        Ok(())
    }

    /// The layout definition of `name`.
    fn definition(&self, name: &PartName) -> Result<LayoutDefinition, PptxError> {
        LayoutDefinition::read(&self.deck.part(name)?.doc).map_err(refused)
    }

    /// The items and looks of the diagram `shape` of `slide`.
    pub fn diagram(&self, slide: SlideId, shape: u32) -> Result<DiagramData, PptxError> {
        let part = self.deck.part(self.deck.slide_part(slide)?)?;
        let on = diagram_of(&part, shape)?;
        let data = self.deck.part(&on.data)?;
        let layout = self.definition(&on.layout)?;
        let named = edit::definitions(&data.doc).map_err(refused)?;
        Ok(DiagramData {
            layout: layout.id.clone(),
            colours: named.colours.map(|c| c.0),
            style: named.style.map(|s| s.0),
            reversed: edit::is_reversed(&data.doc, layout.root_name()).map_err(refused)?,
            items: edit::outline(&data.doc).map_err(refused)?,
        })
    }

    pub(super) fn draft_diagram(
        &mut self,
        slide: SlideId,
        shape: u32,
        op: &DiagramOp,
        drafts: &mut Drafts,
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        let on = diagram_of(self.drafted(drafts, slide)?, shape)?;
        let layout = self.definition(&on.layout)?;
        let data = &mut self.draft_part(drafts, &on.data)?.doc;
        let mut new_id = super::guid;
        let made = match op {
            DiagramOp::AddPoint { near, place, text } => {
                edit::add(data, near.as_deref(), *place, text, &mut new_id).map(|_| ())
            }
            DiagramOp::RemovePoint { point } => edit::remove(data, point),
            DiagramOp::Promote { point } => edit::promote(data, point),
            DiagramOp::Demote { point } => edit::demote(data, point),
            DiagramOp::MovePoint { point, by } => edit::move_by(data, point, *by),
            DiagramOp::SetText { point, text } => edit::set_text(data, point, text),
            DiagramOp::Reverse => {
                edit::is_reversed(data, layout.root_name()).and_then(|reversed| {
                    edit::set_reversed(data, !reversed, layout.root_name(), &layout.id, &mut new_id)
                })
            }
        };
        made.map_err(refused)?;
        // An edit that changes nothing leaves the stored drawing alone.
        let (before, draft) = drafts
            .parts
            .get(&on.data)
            .ok_or_else(|| PptxError::Unsupported(on.data.as_str().to_owned()))?;
        if before.doc.to_bytes() == draft.doc.to_bytes() {
            return Ok(());
        }
        self.redraw_diagram(drafts, slide, shape)?;
        changed.layer(slide, Deck::layer_of(on.top));
        Ok(())
    }

    /// Lays the diagram `shape` of `slide` out as its drafts stand and makes
    /// that its stored drawing.
    pub(super) fn redraw_diagram(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        shape: u32,
    ) -> Result<(), PptxError> {
        let on = diagram_of(self.drafted(drafts, slide)?, shape)?;
        let model = Part::clone(self.draft_part(drafts, &on.data)?);
        let parts = DiagramParts {
            layout: &on.layout,
            style: on.style.as_ref(),
            colours: on.colours.as_ref(),
        };
        let drawn = self
            .deck
            .lay_out_diagram(slide, &model, &parts, on.size)?
            .map_err(refused)?;
        let named = edit::drawing(&model.doc).map(str::to_owned);
        let old = named.as_deref().and_then(|id| {
            let slide = self.drafted(drafts, slide).ok()?;
            slide.target(id).cloned()
        });
        let like = old.as_ref().map_or(DRAWING_NAME, PartName::as_str);
        let new = self.deck.free_name(like)?;
        self.deck
            .package
            .set_part(new.clone(), DRAWING_CONTENT, drawn.doc.to_bytes())?;
        self.deck
            .package
            .set_relationships(Some(&new), &drawn.rels)?;
        let draft = self.drafted(drafts, slide)?;
        let kept = named.filter(|id| draft.rels.iter().any(|r| &r.id == id));
        match kept {
            Some(id) => {
                for relationship in draft.rels.iter_mut().filter(|r| r.id == id) {
                    relationship.target = Target::Part(new.clone());
                }
            }
            None => {
                let id = super::relate(draft, DRAWING_KIND.to_owned(), Target::Part(new));
                let data = self.draft_part(drafts, &on.data)?;
                edit::set_drawing(&mut data.doc, &id).map_err(refused)?;
            }
        }
        Ok(())
    }
}
