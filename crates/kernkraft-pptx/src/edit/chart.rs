// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing a chart on a slide. The chart part is edited like any other; a
//! changed workbook becomes a new part the chart is related to, so that undo
//! finds the old one where it was.

use kernkraft_chart::{edit, new_chart, Cell, ChartOp, NewKind, Stacking, Workbook};
use kernkraft_opc::{NodeId, PartName, Relationship, Target, XmlDoc};
use serde::Serialize;

use super::{Changed, Drafts, EditSession};
use crate::deck::{Part, SlideId};
use crate::shapes::{self, ShapeKind};
use crate::xml;
use crate::{Deck, PptxError};

const NEWER: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";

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

/// The frame of a newer chart inside alternate content, and what stands for
/// it where the kind is not known.
pub(super) fn wrapped_chart(doc: &XmlDoc, node: NodeId) -> Option<(NodeId, Option<NodeId>)> {
    if doc.name(node).local != "AlternateContent" {
        return None;
    }
    let child = |of: NodeId, name: &str| doc.children(of).find(|&c| doc.name(c).local == name);
    let frame = child(child(node, "Choice")?, "graphicFrame")?;
    let data =
        xml::a_child(doc, frame, "graphic").and_then(|g| xml::a_child(doc, g, "graphicData"))?;
    xml::attr(doc, data, "uri").filter(|u| u.ends_with("/chartex"))?;
    let fallback = child(node, "Fallback").and_then(|f| doc.children(f).next());
    Some((frame, fallback))
}

/// A new chart's parts, ready for its frame on a slide.
pub(super) struct MadeChart {
    relationship: String,
    requires: Option<(&'static str, &'static str)>,
}

impl MadeChart {
    /// The frame's XML, with no place yet.
    pub(super) fn frame(&self, id: u32, name: &str, strict: bool) -> String {
        let chart = if self.requires.is_some() {
            NEWER
        } else if strict {
            "http://purl.oclc.org/ooxml/drawingml/chart"
        } else {
            "http://schemas.openxmlformats.org/drawingml/2006/chart"
        };
        let prefix = if self.requires.is_some() { "cx" } else { "c" };
        let frame = format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{name}\"/>\
             <p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm/><a:graphic>\
             <a:graphicData uri=\"{chart}\"><{prefix}:chart xmlns:{prefix}=\"{chart}\" r:id=\"{}\"/>\
             </a:graphicData></a:graphic></p:graphicFrame>",
            self.relationship
        );
        let Some((known, namespace)) = self.requires else {
            return frame;
        };
        format!(
            "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
             <mc:Choice xmlns:{known}=\"{namespace}\" Requires=\"{known}\">{frame}</mc:Choice>\
             <mc:Fallback><p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
             <p:spPr><a:xfrm/><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
             <p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>This chart needs a newer version of PowerPoint.</a:t></a:r></a:p></p:txBody>\
             </p:sp></mc:Fallback></mc:AlternateContent>"
        )
    }
}

impl EditSession {
    /// Adds a new chart's part and workbook to the package and relates the
    /// slide's draft to it.
    pub(super) fn new_chart(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        kind: NewKind,
        stacking: Stacking,
    ) -> Result<MadeChart, PptxError> {
        let strict = xml::is_strict(&self.drafted(drafts, slide)?.doc);
        let made =
            new_chart(kind, stacking, strict).map_err(|e| PptxError::Unsupported(e.to_string()))?;
        let base = super::RELATIONSHIPS[usize::from(strict)];
        let (like, content, relationship) = match made.requires {
            Some(_) => (
                "/ppt/charts/chartEx1.xml",
                "application/vnd.ms-office.chartex+xml",
                "http://schemas.microsoft.com/office/2014/relationships/chartEx".to_owned(),
            ),
            None => (
                "/ppt/charts/chart1.xml",
                "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
                format!("{base}/chart"),
            ),
        };
        let chart = self.deck.free_name(like)?;
        let workbook = self
            .deck
            .free_name("/ppt/embeddings/Microsoft_Excel_Worksheet1.xlsx")?;
        self.deck.package.set_part(
            workbook.clone(),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            made.workbook,
        )?;
        self.deck
            .package
            .set_part(chart.clone(), content, made.part)?;
        self.deck.package.set_relationships(
            Some(&chart),
            &[Relationship {
                id: "rId1".to_owned(),
                kind: format!("{base}/package"),
                target: Target::Part(workbook),
            }],
        )?;
        let draft = self.drafted(drafts, slide)?;
        Ok(MadeChart {
            relationship: super::relate(draft, relationship, Target::Part(chart)),
            requires: made.requires,
        })
    }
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
