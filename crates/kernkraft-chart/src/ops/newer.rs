// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The newer kinds of chart (`cx:chartSpace`) changed in place: their cells
//! and the points cached from them, and their title, legend, labels,
//! gridlines and axis titles.

use super::{escaped, AxisOf, Chart, ChartOp, ChartPart, LegendAt};
use crate::workbook::{Cell, Workbook};
use crate::ChartError;
use kernkraft_opc::{Limits, NodeId, XmlDoc};
use std::sync::Arc;

/// What follows a series' labels, and an axis's title and gridlines, in the
/// order the schema gives them.
const AFTER_LABELS: [&str; 4] = ["dataId", "layoutPr", "axisId", "extLst"];
const AFTER_AXIS_TITLE: [&str; 10] = [
    "units",
    "majorGridlines",
    "minorGridlines",
    "majorTickMarks",
    "minorTickMarks",
    "tickLabels",
    "numFmt",
    "spPr",
    "txPr",
    "extLst",
];
const AFTER_GRIDLINES: [&str; 8] = [
    "minorGridlines",
    "majorTickMarks",
    "minorTickMarks",
    "tickLabels",
    "numFmt",
    "spPr",
    "txPr",
    "extLst",
];

/// Changes the newer chart part `doc` as `op` says, and says whether its
/// workbook changed.
pub(super) fn edit(
    doc: &mut XmlDoc,
    workbook: Option<&mut Workbook>,
    op: &ChartOp,
) -> Result<bool, ChartError> {
    let namespace = doc
        .name(doc.root())
        .namespace
        .unwrap_or_default()
        .to_owned();
    // A strict package keeps the newer chart namespace and takes the strict
    // drawing one.
    let strict = doc.children(doc.root()).any(|c| {
        doc.name(c)
            .namespace
            .is_some_and(|n| n.contains("purl.oclc.org"))
    });
    let drawing = if strict {
        "http://purl.oclc.org/ooxml/drawingml/main"
    } else {
        "http://schemas.openxmlformats.org/drawingml/2006/main"
    }
    .to_owned();
    let mut chart = Chart {
        doc,
        namespace,
        drawing,
    };
    match op {
        ChartOp::SetCells { cells } => {
            let workbook = workbook.ok_or(ChartError::Unsupported(
                "its workbook is missing or cannot be read",
            ))?;
            let writes: Vec<(String, Option<Cell>)> = cells
                .iter()
                .map(|c| (c.reference.clone(), c.value.clone()))
                .collect();
            workbook.write(&writes)?;
            chart.newer_caches(workbook)?;
            Ok(true)
        }
        ChartOp::SetPart(part) => {
            chart.newer_part(part)?;
            Ok(false)
        }
        ChartOp::SetRange { .. }
        | ChartOp::SwitchRowsColumns
        | ChartOp::SetKind { .. }
        | ChartOp::SetStyle { .. } => Err(ChartError::Unsupported(
            "this change to a newer kind of chart",
        )),
    }
}

/// A cell as a point holds it.
fn words(cell: &Cell) -> String {
    match cell {
        Cell::Number(value) => value.to_string(),
        Cell::Text(text) => text.clone(),
    }
}

/// What a data level says of itself besides its points.
#[derive(Default)]
struct Named {
    format: Option<String>,
    name: Option<String>,
}

fn level(column: &[Option<Cell>], numbers: bool, said: &Named) -> String {
    let points: String = column
        .iter()
        .enumerate()
        .filter_map(|(i, cell)| {
            let cell = cell.as_ref()?;
            if numbers && !matches!(cell, Cell::Number(_)) {
                return None;
            }
            Some(format!(
                "<cx:pt idx=\"{i}\">{}</cx:pt>",
                escaped(&words(cell))
            ))
        })
        .collect();
    let mut said_so = String::new();
    for (attribute, value) in [("formatCode", &said.format), ("name", &said.name)] {
        if let Some(value) = value {
            said_so.push_str(&format!(" {attribute}=\"{}\"", escaped(value)));
        }
    }
    format!(
        "<cx:lvl ptCount=\"{}\"{said_so}>{points}</cx:lvl>",
        column.len()
    )
}

impl Chart<'_> {
    /// The elements `xml` writes, with prefixes `cx` and `a`, imported.
    fn newer(&mut self, xml: &str) -> Result<NodeId, ChartError> {
        let wrapped = format!(
            "<w xmlns:cx=\"{}\" xmlns:a=\"{}\">{xml}</w>",
            self.namespace, self.drawing
        );
        let from = XmlDoc::parse(Arc::from(wrapped.into_bytes()), &Limits::default())?;
        let node = from
            .children(from.root())
            .next()
            .ok_or(ChartError::NotAChart)?;
        Ok(self.doc.import(&from, node))
    }

    fn formula_of(&self, node: NodeId) -> Option<String> {
        self.child(node, "f").map(|f| self.doc.text(f))
    }

    /// Writes the cached points and series names anew from the workbook.
    fn newer_caches(&mut self, workbook: &Workbook) -> Result<(), ChartError> {
        let data = self
            .child(self.doc.root(), "chartData")
            .ok_or(ChartError::NotAChart)?;
        for one in self.all(data, "data") {
            for dimension in self.doc.children(one).collect::<Vec<_>>() {
                let numbers = self.local(dimension) == "numDim";
                let Some(mut columns) = self
                    .formula_of(dimension)
                    .and_then(|f| workbook.columns(&f))
                else {
                    continue;
                };
                // Each level keeps its own, the levels standing as before.
                let said: Vec<Named> = self
                    .all(dimension, "lvl")
                    .into_iter()
                    .map(|level| Named {
                        format: self.doc.attr(level, None, "formatCode").map(str::to_owned),
                        name: self.doc.attr(level, None, "name").map(str::to_owned),
                    })
                    .collect();
                // The level nearest a point, the right hand column, comes first.
                columns.reverse();
                self.remove_all(dimension, "lvl")?;
                let unsaid = Named::default();
                for (at, column) in columns.iter().enumerate() {
                    let said = said.get(at).unwrap_or(&unsaid);
                    let node = self.newer(&level(column, numbers, said))?;
                    self.place(dimension, node, &["extLst"])?;
                }
            }
        }
        for series in self.newer_series()? {
            let Some(written) = self
                .child(series, "tx")
                .and_then(|t| self.child(t, "txData"))
            else {
                continue;
            };
            let name = self
                .formula_of(written)
                .and_then(|f| workbook.range(&f))
                .and_then(|cells| cells.into_iter().next().flatten());
            if let (Some(name), Some(value)) = (name, self.child(written, "v")) {
                self.doc.set_text(value, &words(&name))?;
            }
        }
        Ok(())
    }

    fn newer_series(&self) -> Result<Vec<NodeId>, ChartError> {
        let region = self
            .child(self.area()?, "plotAreaRegion")
            .ok_or(ChartError::NotAChart)?;
        Ok(self.all(region, "series"))
    }

    /// The value axis or the category one.
    fn newer_axis(&self, which: AxisOf) -> Result<NodeId, ChartError> {
        let scaling = match which {
            AxisOf::Category => "catScaling",
            AxisOf::Value => "valScaling",
        };
        self.all(self.area()?, "axis")
            .into_iter()
            .find(|&a| self.child(a, scaling).is_some())
            .ok_or(ChartError::Unsupported("a chart with no such axis"))
    }

    fn newer_title(
        &mut self,
        parent: NodeId,
        text: Option<&str>,
        after: &[&str],
        at: &str,
    ) -> Result<(), ChartError> {
        self.remove_all(parent, "title")?;
        if let Some(text) = text {
            let paragraphs: String = text
                .split('\n')
                .map(|line| format!("<a:p><a:r><a:t>{}</a:t></a:r></a:p>", escaped(line)))
                .collect();
            let node = self.newer(&format!(
                "<cx:title{at}><cx:tx><cx:rich><a:bodyPr/>{paragraphs}</cx:rich></cx:tx></cx:title>"
            ))?;
            self.place(parent, node, after)?;
        }
        Ok(())
    }

    fn newer_part(&mut self, part: &ChartPart) -> Result<(), ChartError> {
        match part {
            ChartPart::Title { text } => {
                let chart = self.chart()?;
                let at = " pos=\"t\" align=\"ctr\" overlay=\"0\"";
                self.newer_title(chart, text.as_deref(), &["plotArea"], at)?;
            }
            ChartPart::Legend { at } => {
                let chart = self.chart()?;
                self.remove_all(chart, "legend")?;
                if let Some(at) = at {
                    let side = match at {
                        LegendAt::Right => "r",
                        LegendAt::Left => "l",
                        LegendAt::Top => "t",
                        LegendAt::Bottom => "b",
                    };
                    let node = self.newer(&format!(
                        "<cx:legend pos=\"{side}\" align=\"ctr\" overlay=\"0\"/>"
                    ))?;
                    self.place(chart, node, &["extLst"])?;
                }
            }
            ChartPart::DataLabels { shown } => {
                for series in self.newer_series()? {
                    self.remove_all(series, "dataLabels")?;
                    if *shown {
                        let node = self.newer(
                            "<cx:dataLabels><cx:visibility seriesName=\"0\" categoryName=\"0\" value=\"1\"/></cx:dataLabels>",
                        )?;
                        self.place(series, node, &AFTER_LABELS)?;
                    }
                }
            }
            ChartPart::Gridlines { shown } => {
                let axis = self.newer_axis(AxisOf::Value)?;
                self.remove_all(axis, "majorGridlines")?;
                if *shown {
                    let node = self.newer("<cx:majorGridlines/>")?;
                    self.place(axis, node, &AFTER_GRIDLINES)?;
                }
            }
            ChartPart::AxisTitle { axis, text } => {
                let axis = self.newer_axis(*axis)?;
                self.newer_title(axis, text.as_deref(), &AFTER_AXIS_TITLE, "")?;
            }
        }
        Ok(())
    }
}
