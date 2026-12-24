// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing a chart on a slide. The chart part is edited like any other; a
//! changed workbook becomes a new part the chart is related to, so that undo
//! finds the old one where it was.

use kernkraft_chart::{edit, Cell, ChartOp, Workbook};
use kernkraft_opc::{NodeId, PartName, Target, XmlDoc};
use serde::Serialize;

use super::{Changed, Drafts, EditSession};
use crate::deck::{Part, SlideId};
use crate::shapes::{self, ShapeKind};
use crate::xml;
use crate::{Deck, PptxError};

/// The cells of a chart's workbook, as its data editor shows them.
#[derive(Debug, Clone, Serialize)]
pub struct ChartData {
    pub sheet: String,
    /// From A1, by row.
    pub cells: Vec<Vec<Option<Cell>>>,
}

/// The shape `id` under `tree` with the top level shape that holds it.
fn find(doc: &XmlDoc, tree: NodeId, id: u32, top: Option<u32>) -> Option<(NodeId, u32)> {
    for shape in shapes::children(doc, tree) {
        let top = top.unwrap_or(shape.id);
        if shape.id == id {
            return Some((shape.node, top));
        }
        if shape.kind == ShapeKind::Group {
            if let Some(found) = find(doc, shape.node, id, Some(top)) {
                return Some(found);
            }
        }
    }
    None
}

/// The chart part the frame `shape` of `slide` shows, and the top level
/// shape it is in.
fn chart_of(slide: &Part, shape: u32) -> Result<(PartName, u32), PptxError> {
    let doc = &slide.doc;
    let tree = shapes::tree(doc).ok_or(PptxError::NoShape(shape))?;
    let (node, top) = find(doc, tree, shape, None).ok_or(PptxError::NoShape(shape))?;
    let name = xml::a_child(doc, node, "graphic")
        .and_then(|g| xml::a_child(doc, g, "graphicData"))
        .and_then(|d| doc.children(d).find(|&c| xml::local(doc, c) == "chart"))
        .and_then(|c| xml::related(doc, c, "id"))
        .and_then(|id| slide.target(id))
        .ok_or_else(|| PptxError::Unsupported("a shape that is not a chart".to_owned()))?;
    Ok((name.clone(), top))
}

impl EditSession {
    fn workbook(&self, chart: &Part) -> Result<Option<(PartName, Workbook)>, PptxError> {
        let Some(name) = chart.of_kind("/package") else {
            return Ok(None);
        };
        let bytes = self.deck.package.part(name)?.into_owned();
        let book = Workbook::from_bytes(bytes, &self.deck.options.limits)
            .map_err(|e| PptxError::Unsupported(format!("the chart's workbook: {e}")))?;
        Ok(Some((name.clone(), book)))
    }

    /// The data behind the chart `shape` of `slide`.
    pub fn chart_data(&self, slide: SlideId, shape: u32) -> Result<ChartData, PptxError> {
        let part = self.deck.part(self.deck.slide_part(slide)?)?;
        let (name, _) = chart_of(&part, shape)?;
        let chart = self.deck.part(&name)?;
        let (_, book) = self
            .workbook(&chart)?
            .ok_or_else(|| PptxError::Unsupported("a chart with no workbook".to_owned()))?;
        let (sheet, cells) = book
            .used()
            .map_err(|e| PptxError::Unsupported(e.to_string()))?;
        Ok(ChartData { sheet, cells })
    }

    pub(super) fn draft_chart(
        &mut self,
        slide: SlideId,
        shape: u32,
        op: &ChartOp,
        drafts: &mut Drafts,
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        let (name, top) = chart_of(self.drafted(drafts, slide)?, shape)?;
        let draft = self.draft_part(drafts, &name)?;
        // A workbook that cannot be read still leaves kind, style and parts
        // to be changed; an edit of data then says why not.
        let mut book = self.workbook(draft).ok().flatten();
        let rewritten = edit(&mut draft.doc, book.as_mut().map(|b| &mut b.1), op)
            .map_err(|e| PptxError::Unsupported(e.to_string()))?;
        if let Some((old, book)) = book.filter(|_| rewritten) {
            let new = self.deck.free_name(old.as_str())?;
            let content = self
                .deck
                .package
                .content_type(&old)
                .unwrap_or_default()
                .to_owned();
            let bytes = book
                .to_bytes()
                .map_err(|e| PptxError::Unsupported(e.to_string()))?;
            self.deck.package.set_part(new.clone(), &content, bytes)?;
            let draft = self.draft_part(drafts, &name)?;
            for relationship in &mut draft.rels {
                if relationship.target == Target::Part(old.clone()) {
                    relationship.target = Target::Part(new.clone());
                }
            }
        }
        changed.layer(slide, Deck::layer_of(top));
        Ok(())
    }
}
