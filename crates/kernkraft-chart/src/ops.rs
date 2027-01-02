// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing a chart (ECMA-376 Part 1, 21.2): its data, in the embedded
//! workbook and the cached values together, its kind, style and parts.

use std::sync::Arc;

use kernkraft_opc::{Limits, Name, NodeId, XmlDoc};
use serde::{Deserialize, Serialize};

use crate::workbook::{cell_name, column_name, unquoted, Cell, Workbook};
use crate::ChartError;

mod newer;

/// More series than a chart can show apart.
const MOST_SERIES: usize = 255;
/// `ST_Style`'s range (21.2.3.46).
const STYLES: std::ops::RangeInclusive<u32> = 1..=48;
/// The ids Kern gives new axes, any two that differ.
const AXIS_IDS: [u32; 2] = [500_000_001, 500_000_002];
const PLOTS: [&str; 16] = [
    "areaChart",
    "area3DChart",
    "lineChart",
    "line3DChart",
    "stockChart",
    "radarChart",
    "scatterChart",
    "pieChart",
    "pie3DChart",
    "doughnutChart",
    "barChart",
    "bar3DChart",
    "ofPieChart",
    "surfaceChart",
    "surface3DChart",
    "bubbleChart",
];
const AXES: [&str; 4] = ["catAx", "valAx", "dateAx", "serAx"];

/// A cell and what is to be in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellEdit {
    /// `B2`, or `Sheet1!B2`; the first sheet where no sheet is named.
    pub reference: String,
    /// Nothing empties the cell.
    pub value: Option<Cell>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChartKind {
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
    Scatter,
    Radar,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stacking {
    /// Side by side for bars, laid over each other for lines and areas.
    #[default]
    None,
    Stacked,
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LegendAt {
    Right,
    Left,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AxisOf {
    Category,
    Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "part")]
pub enum ChartPart {
    /// The words, or no title.
    Title {
        text: Option<String>,
    },
    Legend {
        at: Option<LegendAt>,
    },
    DataLabels {
        shown: bool,
    },
    /// The value axis's major gridlines.
    Gridlines {
        shown: bool,
    },
    AxisTitle {
        axis: AxisOf,
        text: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum ChartOp {
    SetCells {
        cells: Vec<CellEdit>,
    },
    /// The block of cells the chart shows, such as `Sheet1!A1:D5`: names in
    /// its first row, categories in its first column, or the other way round
    /// where the chart's series run in rows.
    SetRange {
        range: String,
    },
    SwitchRowsColumns,
    SetKind {
        kind: ChartKind,
        #[serde(default)]
        stacking: Stacking,
    },
    SetStyle {
        style: u32,
    },
    SetPart(ChartPart),
}

/// The block of cells a chart's series come from.
#[derive(Debug, Clone, PartialEq)]
struct Block {
    sheet: String,
    first: (u32, u32),
    last: (u32, u32),
    /// Each series is a column.
    in_columns: bool,
}

impl Block {
    fn parse(range: &str, in_columns: bool, workbook: &Workbook) -> Result<Block, ChartError> {
        let bad = || ChartError::NoCell(range.to_owned());
        let (sheet, cells) = match range.rsplit_once('!') {
            Some((sheet, cells)) => (unquoted(sheet), cells),
            None => (workbook.first_sheet().ok_or_else(bad)?.to_owned(), range),
        };
        let (first, last) = cells.split_once(':').ok_or_else(bad)?;
        let (a, b) = (
            cell_name(first).ok_or_else(bad)?,
            cell_name(last).ok_or_else(bad)?,
        );
        let block = Block {
            sheet,
            first: (a.0.min(b.0), a.1.min(b.1)),
            last: (a.0.max(b.0), a.1.max(b.1)),
            in_columns,
        };
        if block.first.0 == block.last.0 || block.first.1 == block.last.1 {
            return Err(ChartError::Unsupported(
                "a range needs a row of names and a column of categories",
            ));
        }
        if block.series_count() > MOST_SERIES {
            return Err(ChartError::Unsupported("that many series"));
        }
        Ok(block)
    }

    fn series_count(&self) -> usize {
        let (a, b) = if self.in_columns {
            (self.first.0, self.last.0)
        } else {
            (self.first.1, self.last.1)
        };
        (b - a) as usize
    }

    fn reference(&self, first: (u32, u32), last: (u32, u32)) -> String {
        let sheet = if self.sheet.chars().all(|c| c.is_alphanumeric()) {
            self.sheet.clone()
        } else {
            format!("'{}'", self.sheet.replace('\'', "''"))
        };
        let cell = |c: (u32, u32)| format!("${}${}", column_name(c.0), c.1 + 1);
        if first == last {
            format!("{sheet}!{}", cell(first))
        } else {
            format!("{sheet}!{}:{}", cell(first), cell(last))
        }
    }

    /// The formulas for series `i`'s name, categories and values.
    fn series(&self, i: u32) -> (String, String, String) {
        let (f, l) = (self.first, self.last);
        if self.in_columns {
            let x = f.0 + 1 + i;
            (
                self.reference((x, f.1), (x, f.1)),
                self.reference((f.0, f.1 + 1), (f.0, l.1)),
                self.reference((x, f.1 + 1), (x, l.1)),
            )
        } else {
            let y = f.1 + 1 + i;
            (
                self.reference((f.0, y), (f.0, y)),
                self.reference((f.0 + 1, f.1), (l.0, f.1)),
                self.reference((f.0 + 1, y), (l.0, y)),
            )
        }
    }
}

struct Chart<'a> {
    doc: &'a mut XmlDoc,
    /// The chart namespace of this part, transitional or strict.
    namespace: String,
    drawing: String,
}

impl Chart<'_> {
    fn local(&self, node: NodeId) -> &str {
        self.doc.name(node).local
    }

    fn child(&self, node: NodeId, name: &str) -> Option<NodeId> {
        self.doc.children(node).find(|&c| self.local(c) == name)
    }

    fn all(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        self.doc
            .children(node)
            .filter(|&c| self.local(c) == name)
            .collect()
    }

    fn val(&self, node: NodeId, name: &str) -> Option<String> {
        self.child(node, name)
            .and_then(|c| self.doc.attr(c, None, "val"))
            .map(str::to_owned)
    }

    fn chart(&self) -> Result<NodeId, ChartError> {
        self.child(self.doc.root(), "chart")
            .ok_or(ChartError::NotAChart)
    }

    fn area(&self) -> Result<NodeId, ChartError> {
        self.child(self.chart()?, "plotArea")
            .ok_or(ChartError::NotAChart)
    }

    fn plots(&self) -> Result<Vec<NodeId>, ChartError> {
        let area = self.area()?;
        Ok(self
            .doc
            .children(area)
            .filter(|&c| PLOTS.contains(&self.local(c)))
            .collect())
    }

    /// The elements `xml` writes, with prefixes `c` and `a`, imported.
    fn build(&mut self, xml: &str) -> Result<Vec<NodeId>, ChartError> {
        let wrapped = format!(
            "<w xmlns:c=\"{}\" xmlns:a=\"{}\">{xml}</w>",
            self.namespace, self.drawing
        );
        let from = XmlDoc::parse(Arc::from(wrapped.into_bytes()), &Limits::default())?;
        let nodes: Vec<NodeId> = from.children(from.root()).collect();
        Ok(nodes
            .into_iter()
            .map(|n| self.doc.import(&from, n))
            .collect())
    }

    fn one(&mut self, xml: &str) -> Result<NodeId, ChartError> {
        self.build(xml)?
            .into_iter()
            .next()
            .ok_or(ChartError::NotAChart)
    }

    /// Puts `node` in `parent` before the first child named in `after`, or
    /// last.
    fn place(&mut self, parent: NodeId, node: NodeId, after: &[&str]) -> Result<(), ChartError> {
        let count = self.doc.children(parent).count();
        let at = self
            .doc
            .children(parent)
            .position(|c| after.contains(&self.local(c)))
            .unwrap_or(count);
        Ok(self.doc.insert(parent, at, node)?)
    }

    fn remove_all(&mut self, parent: NodeId, name: &str) -> Result<(), ChartError> {
        for node in self.all(parent, name) {
            self.doc.remove(node)?;
        }
        Ok(())
    }

    /// Replaces `parent`'s `name` children by the element `xml` writes, placed
    /// before the first of `after`.
    fn replace(
        &mut self,
        parent: NodeId,
        name: &str,
        xml: Option<&str>,
        after: &[&str],
    ) -> Result<(), ChartError> {
        self.remove_all(parent, name)?;
        if let Some(xml) = xml {
            let node = self.one(xml)?;
            self.place(parent, node, after)?;
        }
        Ok(())
    }

    /// Every element below `node` that refers to cells.
    fn references(&self, node: NodeId, out: &mut Vec<NodeId>) {
        for child in self.doc.children(node) {
            match self.local(child) {
                "numRef" | "strRef" | "multiLvlStrRef" => out.push(child),
                _ => self.references(child, out),
            }
        }
    }

    fn formula(&self, reference: NodeId) -> Option<String> {
        self.child(reference, "f").map(|f| self.doc.text(f))
    }

    /// Writes `reference`'s cache anew from the workbook.
    fn refresh(&mut self, reference: NodeId, workbook: &Workbook) -> Result<(), ChartError> {
        let Some(columns) = self.formula(reference).and_then(|f| workbook.columns(&f)) else {
            return Ok(());
        };
        let kind = self.local(reference).to_owned();
        let code = ["numCache"]
            .iter()
            .find_map(|c| self.child(reference, c))
            .and_then(|c| self.child(c, "formatCode"))
            .map(|c| self.doc.text(c));
        let rows = columns.first().map_or(0, Vec::len);
        // One cache of points, down a column or along a row.
        let flat: Vec<&Option<Cell>> = columns.iter().flatten().collect();
        let points = |cells: &mut dyn Iterator<Item = &Option<Cell>>| {
            cells
                .enumerate()
                .filter_map(|(i, cell)| {
                    let value = match cell.as_ref()? {
                        Cell::Number(n) => n.to_string(),
                        Cell::Text(t) => escaped(t),
                    };
                    Some(format!("<c:pt idx=\"{i}\"><c:v>{value}</c:v></c:pt>"))
                })
                .collect::<String>()
        };
        let count = flat.len();
        let xml = match kind.as_str() {
            "numRef" => {
                let numbers: Vec<Option<Cell>> = flat
                    .iter()
                    .map(|&c| c.clone().filter(|c| matches!(c, Cell::Number(_))))
                    .collect();
                format!(
                    "<c:numCache><c:formatCode>{}</c:formatCode><c:ptCount val=\"{count}\"/>{}</c:numCache>",
                    escaped(code.as_deref().unwrap_or("General")),
                    points(&mut numbers.iter())
                )
            }
            "strRef" => format!(
                "<c:strCache><c:ptCount val=\"{count}\"/>{}</c:strCache>",
                points(&mut flat.iter().copied())
            ),
            _ => {
                // The level nearest the axis is the last column.
                let levels: String = columns
                    .iter()
                    .rev()
                    .map(|c| format!("<c:lvl>{}</c:lvl>", points(&mut c.iter())))
                    .collect();
                format!(
                    "<c:multiLvlStrCache><c:ptCount val=\"{rows}\"/>{levels}</c:multiLvlStrCache>"
                )
            }
        };
        for cache in ["numCache", "strCache", "multiLvlStrCache"] {
            self.remove_all(reference, cache)?;
        }
        let node = self.one(&xml)?;
        self.place(reference, node, &["extLst"])
    }

    fn refresh_all(&mut self, workbook: &Workbook) -> Result<(), ChartError> {
        let mut references = Vec::new();
        self.references(self.doc.root(), &mut references);
        for reference in references {
            self.refresh(reference, workbook)?;
        }
        Ok(())
    }

    /// Refreshes the caches whose cells were written. The others stay as the
    /// program that made them computed them.
    fn refresh_covering(
        &mut self,
        workbook: &Workbook,
        written: &[(String, Option<Cell>)],
    ) -> Result<(), ChartError> {
        let mut references = Vec::new();
        self.references(self.doc.root(), &mut references);
        for reference in references {
            let touched = self
                .formula(reference)
                .is_some_and(|f| workbook.covers(&f, written));
            if touched {
                self.refresh(reference, workbook)?;
            }
        }
        Ok(())
    }

    /// The block the series of the chart's one plot come from, as their
    /// references stand.
    fn block(&self, workbook: &Workbook) -> Result<Block, ChartError> {
        let odd = ChartError::Unsupported("its series do not come from one block of cells");
        let series: Vec<NodeId> = self
            .plots()?
            .iter()
            .flat_map(|&p| self.all(p, "ser"))
            .collect();
        let mut low = (u32::MAX, u32::MAX);
        let mut high = (0, 0);
        let mut sheet = None;
        let mut in_columns = true;
        for node in series {
            let mut named = None;
            for name in ["tx", "cat", "val", "xVal", "yVal"] {
                let mut references = Vec::new();
                if let Some(holder) = self.child(node, name) {
                    self.references(holder, &mut references);
                }
                for reference in references {
                    let Some(formula) = self.formula(reference) else {
                        continue;
                    };
                    let Some((own, cells)) = formula.rsplit_once('!') else {
                        return Err(odd);
                    };
                    let (first, last) = cells.split_once(':').unwrap_or((cells, cells));
                    let (Some(a), Some(b)) = (cell_name(first), cell_name(last)) else {
                        return Err(odd);
                    };
                    let own = unquoted(own);
                    if sheet.as_ref().is_some_and(|s| *s != own) {
                        return Err(odd);
                    }
                    sheet = Some(own);
                    low = (low.0.min(a.0).min(b.0), low.1.min(a.1).min(b.1));
                    high = (high.0.max(a.0).max(b.0), high.1.max(a.1).max(b.1));
                    // A name beside its values heads a row, one above them
                    // a column; with no name the values' shape says.
                    if name == "tx" {
                        named = Some(a);
                    } else if matches!(name, "val" | "yVal") {
                        in_columns = named.map_or(a.0 == b.0, |n| n.0 == a.0);
                    }
                }
            }
        }
        let sheet = sheet.or_else(|| workbook.first_sheet().map(str::to_owned));
        match sheet {
            Some(sheet) if low.0 < high.0 && low.1 < high.1 => Ok(Block {
                sheet,
                first: low,
                last: high,
                in_columns,
            }),
            _ => Err(odd),
        }
    }

    /// Makes the series of the one plot stand for `block`.
    fn rebuild(&mut self, block: &Block, workbook: &Workbook) -> Result<(), ChartError> {
        let plots = self.plots()?;
        let [plot] = plots[..] else {
            return Err(ChartError::Unsupported("it combines several kinds"));
        };
        if self.local(plot) == "bubbleChart" || self.local(plot) == "stockChart" {
            return Err(ChartError::Unsupported(
                "its series take more than one value",
            ));
        }
        let scatter = self.local(plot) == "scatterChart";
        let (categories, values) = if scatter {
            ("xVal", "yVal")
        } else {
            ("cat", "val")
        };
        let old = self.all(plot, "ser");
        let template = self.doc.clone();
        let count = block.series_count();
        let mut made = Vec::new();
        for i in 0..count {
            // Below `MOST_SERIES`.
            let number = i as u32;
            let node = match old.get(i) {
                Some(&node) => node,
                None => match old.last() {
                    Some(&last) => {
                        let copy = self.doc.import(&template, last);
                        // A new series takes its own colours.
                        for name in ["spPr", "dPt", "dLbls", "trendline", "errBars"] {
                            self.remove_all(copy, name)?;
                        }
                        copy
                    }
                    None => self.one("<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/></c:ser>")?,
                },
            };
            for name in ["idx", "order"] {
                if let Some(child) = self.child(node, name) {
                    self.doc
                        .set_attr(child, plain("val"), &number.to_string())?;
                }
            }
            let (name, category, value) = block.series(number);
            let reference = |tag: &str, kind: &str, formula: &str| {
                format!(
                    "<c:{tag}><c:{kind}><c:f>{}</c:f></c:{kind}></c:{tag}>",
                    escaped(formula)
                )
            };
            let words = block_is_words(workbook, &category);
            let category_kind = if words { "strRef" } else { "numRef" };
            let parts = [
                (
                    "tx",
                    reference("tx", "strRef", &name),
                    &[
                        "spPr",
                        "invertIfNegative",
                        "marker",
                        "dPt",
                        "dLbls",
                        "cat",
                        "val",
                        "xVal",
                        "yVal",
                        "explosion",
                        "trendline",
                        "errBars",
                        "smooth",
                        "shape",
                        "extLst",
                    ][..],
                ),
                (
                    categories,
                    reference(categories, category_kind, &category),
                    &["val", "yVal", "smooth", "shape", "extLst"][..],
                ),
                (
                    values,
                    reference(values, "numRef", &value),
                    &["smooth", "shape", "extLst"][..],
                ),
            ];
            for (tag, xml, after) in parts {
                self.replace(node, tag, Some(&xml), after)?;
            }
            made.push(node);
        }
        for node in old.into_iter().skip(count) {
            self.doc.remove(node)?;
        }
        for (i, &node) in made.iter().enumerate() {
            if self.doc.children(plot).any(|c| c == node) {
                continue;
            }
            let at = match i.checked_sub(1) {
                Some(before) => self
                    .doc
                    .children(plot)
                    .position(|c| c == made[before])
                    .map_or(0, |p| p + 1),
                None => self
                    .doc
                    .children(plot)
                    .take_while(|&c| {
                        matches!(
                            self.local(c),
                            "barDir" | "grouping" | "scatterStyle" | "radarStyle" | "varyColors"
                        )
                    })
                    .count(),
            };
            self.doc.insert(plot, at, node)?;
        }
        self.refresh_all(workbook)
    }

    fn set_kind(&mut self, kind: ChartKind, stacking: Stacking) -> Result<(), ChartError> {
        let plots = self.plots()?;
        if plots.is_empty() {
            return Err(ChartError::NotAChart);
        }
        if plots.iter().any(|&p| {
            matches!(
                self.local(p),
                "bubbleChart" | "stockChart" | "surfaceChart" | "surface3DChart"
            )
        }) {
            return Err(ChartError::Unsupported(
                "its data does not fit another kind",
            ));
        }
        let scatter_before = plots.iter().any(|&p| self.local(p) == "scatterChart");
        let series: Vec<NodeId> = plots.iter().flat_map(|&p| self.all(p, "ser")).collect();
        let (tag, head) = match kind {
            ChartKind::Column | ChartKind::Bar => {
                let direction = if kind == ChartKind::Bar { "bar" } else { "col" };
                let grouping = match stacking {
                    Stacking::None => "clustered",
                    Stacking::Stacked => "stacked",
                    Stacking::Percent => "percentStacked",
                };
                (
                    "barChart",
                    format!("<c:barDir val=\"{direction}\"/><c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>"),
                )
            }
            ChartKind::Line | ChartKind::Area => {
                let grouping = match stacking {
                    Stacking::None => "standard",
                    Stacking::Stacked => "stacked",
                    Stacking::Percent => "percentStacked",
                };
                let tag = if kind == ChartKind::Line {
                    "lineChart"
                } else {
                    "areaChart"
                };
                (
                    tag,
                    format!("<c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>"),
                )
            }
            ChartKind::Pie => ("pieChart", "<c:varyColors val=\"1\"/>".to_owned()),
            ChartKind::Doughnut => ("doughnutChart", "<c:varyColors val=\"1\"/>".to_owned()),
            ChartKind::Scatter => (
                "scatterChart",
                "<c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>".to_owned(),
            ),
            ChartKind::Radar => (
                "radarChart",
                "<c:radarStyle val=\"marker\"/><c:varyColors val=\"0\"/>".to_owned(),
            ),
        };
        if let [plot] = plots[..] {
            if self.local(plot) == tag {
                return self.regroup(plot, kind, stacking);
            }
        }
        let axes = !matches!(kind, ChartKind::Pie | ChartKind::Doughnut);
        let tail = match kind {
            ChartKind::Column | ChartKind::Bar => {
                let overlap = if stacking == Stacking::None {
                    ""
                } else {
                    "<c:overlap val=\"100\"/>"
                };
                format!("<c:gapWidth val=\"150\"/>{overlap}")
            }
            ChartKind::Line => "<c:marker val=\"1\"/>".to_owned(),
            ChartKind::Pie => "<c:firstSliceAng val=\"0\"/>".to_owned(),
            ChartKind::Doughnut => {
                "<c:firstSliceAng val=\"0\"/><c:holeSize val=\"50\"/>".to_owned()
            }
            _ => String::new(),
        };
        let ids = if axes {
            format!(
                "<c:axId val=\"{}\"/><c:axId val=\"{}\"/>",
                AXIS_IDS[0], AXIS_IDS[1]
            )
        } else {
            String::new()
        };
        let group = self.one(&format!("<c:{tag}>{head}{tail}{ids}</c:{tag}>"))?;
        let area = self.area()?;
        let first = self
            .doc
            .children(area)
            .position(|c| c == plots[0])
            .unwrap_or(0);
        self.doc.insert(area, first, group)?;
        // The series go after the grouping and before what follows them.
        let head_count = self
            .doc
            .children(group)
            .take_while(|&c| {
                matches!(
                    self.local(c),
                    "barDir" | "grouping" | "scatterStyle" | "radarStyle" | "varyColors"
                )
            })
            .count();
        for (i, &node) in series.iter().enumerate() {
            self.doc.move_to(node, group, head_count + i)?;
            self.reshape(node, kind, scatter_before)?;
        }
        // Labels set for the whole plot go with the series they label.
        if let Some(labels) = self.child(plots[0], "dLbls") {
            self.doc.move_to(labels, group, head_count + series.len())?;
        }
        for plot in plots {
            self.doc.remove(plot)?;
        }
        self.axes(area, kind)
    }

    /// Changes how a plot that is already of the kind asked for groups its
    /// series, leaving the rest of it.
    fn regroup(
        &mut self,
        plot: NodeId,
        kind: ChartKind,
        stacking: Stacking,
    ) -> Result<(), ChartError> {
        let bars = matches!(kind, ChartKind::Column | ChartKind::Bar);
        if bars {
            let direction = if kind == ChartKind::Bar { "bar" } else { "col" };
            if let Some(held) = self.child(plot, "barDir") {
                self.doc.set_attr(held, plain("val"), direction)?;
            }
        }
        if let Some(grouping) = self.child(plot, "grouping") {
            let value = match stacking {
                Stacking::None if bars => "clustered",
                Stacking::None => "standard",
                Stacking::Stacked => "stacked",
                Stacking::Percent => "percentStacked",
            };
            self.doc.set_attr(grouping, plain("val"), value)?;
        }
        if !bars {
            return Ok(());
        }
        // Stacked bars stand on one another; side by side ones keep any gap
        // or overlap of their own.
        let full = self
            .child(plot, "overlap")
            .is_some_and(|o| self.doc.attr(o, None, "val") == Some("100"));
        let after = ["serLines", "axId", "extLst"];
        if stacking != Stacking::None {
            self.replace(plot, "overlap", Some("<c:overlap val=\"100\"/>"), &after)
        } else if full {
            self.remove_all(plot, "overlap")
        } else {
            Ok(())
        }
    }

    /// Gives a series the children its new kind takes, in that kind's order.
    fn reshape(
        &mut self,
        series: NodeId,
        kind: ChartKind,
        scatter_before: bool,
    ) -> Result<(), ChartError> {
        let scatter = kind == ChartKind::Scatter;
        if scatter != scatter_before {
            let pairs = if scatter {
                [("cat", "xVal"), ("val", "yVal")]
            } else {
                [("xVal", "cat"), ("yVal", "val")]
            };
            for (from, to) in pairs {
                if let Some(node) = self.child(series, from) {
                    self.doc.rename(node, to)?;
                }
            }
        }
        let order: &[&str] = match kind {
            ChartKind::Column | ChartKind::Bar => &[
                "idx",
                "order",
                "tx",
                "spPr",
                "invertIfNegative",
                "pictureOptions",
                "dPt",
                "dLbls",
                "trendline",
                "errBars",
                "cat",
                "val",
                "shape",
                "extLst",
            ],
            ChartKind::Line => &[
                "idx",
                "order",
                "tx",
                "spPr",
                "marker",
                "dPt",
                "dLbls",
                "trendline",
                "errBars",
                "cat",
                "val",
                "smooth",
                "extLst",
            ],
            ChartKind::Area => &[
                "idx",
                "order",
                "tx",
                "spPr",
                "pictureOptions",
                "dPt",
                "dLbls",
                "trendline",
                "errBars",
                "cat",
                "val",
                "extLst",
            ],
            ChartKind::Pie | ChartKind::Doughnut => &[
                "idx",
                "order",
                "tx",
                "spPr",
                "explosion",
                "dPt",
                "dLbls",
                "cat",
                "val",
                "extLst",
            ],
            ChartKind::Scatter => &[
                "idx",
                "order",
                "tx",
                "spPr",
                "marker",
                "dPt",
                "dLbls",
                "trendline",
                "errBars",
                "xVal",
                "yVal",
                "smooth",
                "extLst",
            ],
            ChartKind::Radar => &[
                "idx", "order", "tx", "spPr", "marker", "dPt", "dLbls", "cat", "val", "extLst",
            ],
        };
        for child in self.doc.children(series).collect::<Vec<_>>() {
            if !order.contains(&self.local(child)) {
                self.doc.remove(child)?;
            }
        }
        // A label's place may not exist in the new kind.
        if let Some(labels) = self.child(series, "dLbls") {
            self.remove_all(labels, "dLblPos")?;
            for label in self.all(labels, "dLbl") {
                self.remove_all(label, "dLblPos")?;
            }
        }
        let added = match kind {
            ChartKind::Column | ChartKind::Bar => Some(("invertIfNegative", "0")),
            ChartKind::Line | ChartKind::Scatter => Some(("smooth", "0")),
            _ => None,
        };
        if let Some((name, value)) = added {
            if self.child(series, name).is_none() {
                let node = self.one(&format!("<c:{name} val=\"{value}\"/>"))?;
                self.doc.insert(series, 0, node)?;
            }
        }
        let mut at = 0;
        for name in order {
            for node in self.all(series, name) {
                self.doc.move_to(node, series, at)?;
                at += 1;
            }
        }
        Ok(())
    }

    /// Keeps the axes where they suit the kind, and makes new ones where not.
    fn axes(&mut self, area: NodeId, kind: ChartKind) -> Result<(), ChartError> {
        let existing: Vec<NodeId> = self
            .doc
            .children(area)
            .filter(|&c| AXES.contains(&self.local(c)))
            .collect();
        let plot = self
            .plots()?
            .first()
            .copied()
            .ok_or(ChartError::NotAChart)?;
        if matches!(kind, ChartKind::Pie | ChartKind::Doughnut) {
            for axis in existing {
                self.doc.remove(axis)?;
            }
            return Ok(());
        }
        let wanted: [&str; 2] = if kind == ChartKind::Scatter {
            ["valAx", "valAx"]
        } else {
            ["catAx", "valAx"]
        };
        // The first axis of each sort stays with all it holds, a date axis
        // standing for a category axis; a second pair of a combined chart
        // has nothing left to measure.
        let mut kept = Vec::with_capacity(wanted.len());
        for sort in wanted {
            let found = existing.iter().copied().find(|&a| {
                let local = self.local(a);
                !kept.contains(&a) && (local == sort || (sort == "catAx" && local == "dateAx"))
            });
            kept.extend(found);
        }
        let (first, second) = if kind == ChartKind::Bar {
            ("l", "b")
        } else {
            ("b", "l")
        };
        if kept.len() == wanted.len() {
            let ids: Vec<String> = kept.iter().filter_map(|&a| self.val(a, "axId")).collect();
            for (node, id) in self.all(plot, "axId").into_iter().zip(&ids) {
                self.doc.set_attr(node, plain("val"), id)?;
            }
            for (at, (&axis, side)) in kept.iter().zip([first, second]).enumerate() {
                if let Some(position) = self.child(axis, "axPos") {
                    self.doc.set_attr(position, plain("val"), side)?;
                }
                // The two cross one another, whatever they crossed before.
                if let (Some(cross), Some(other)) = (self.child(axis, "crossAx"), ids.get(1 - at)) {
                    self.doc.set_attr(cross, plain("val"), other)?;
                }
            }
            for axis in existing.into_iter().filter(|a| !kept.contains(a)) {
                self.doc.remove(axis)?;
            }
            return Ok(());
        }
        for axis in existing {
            self.doc.remove(axis)?;
        }
        let [a, b] = AXIS_IDS;
        let axis = |tag: &str, id: u32, cross: u32, side: &str, grid: bool| {
            let grid = if grid { "<c:majorGridlines/>" } else { "" };
            let tail = if tag == "catAx" {
                "<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/>"
            } else {
                "<c:crossBetween val=\"between\"/>"
            };
            format!(
                "<c:{tag}><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling>\
                 <c:delete val=\"0\"/><c:axPos val=\"{side}\"/>{grid}\
                 <c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/>\
                 <c:crossAx val=\"{cross}\"/><c:crosses val=\"autoZero\"/>{tail}</c:{tag}>"
            )
        };
        let xml = format!(
            "{}{}",
            axis(wanted[0], a, b, first, false),
            axis(wanted[1], b, a, second, true)
        );
        for node in self.build(&xml)? {
            self.place(area, node, &["dTable", "spPr", "extLst"])?;
        }
        Ok(())
    }

    fn set_style(&mut self, style: u32) -> Result<(), ChartError> {
        if !STYLES.contains(&style) {
            return Err(ChartError::Unsupported("chart styles are 1 to 48"));
        }
        let root = self.doc.root();
        // A newer style in alternate content would win over this one.
        for node in self.all(root, "AlternateContent") {
            if self.holds_a_style(node) {
                self.doc.remove(node)?;
            }
        }
        let xml = format!("<c:style val=\"{style}\"/>");
        self.replace(
            root,
            "style",
            Some(&xml),
            &["clrMapOvr", "pivotSource", "protection", "chart"],
        )
    }

    fn holds_a_style(&self, node: NodeId) -> bool {
        self.local(node) == "style" || self.doc.children(node).any(|c| self.holds_a_style(c))
    }

    /// The category or value axis of a plot area. Scatter and bubble charts
    /// have two value axes: the one along the bottom or top takes the part of
    /// the categories.
    fn axis(&self, area: NodeId, which: AxisOf) -> Option<NodeId> {
        let named = self
            .doc
            .children(area)
            .find(|&c| matches!(self.local(c), "catAx" | "dateAx"));
        let values = self.all(area, "valAx");
        if named.is_some() || values.len() < 2 {
            return match which {
                AxisOf::Category => named,
                AxisOf::Value => values.first().copied(),
            };
        }
        let lies = |&axis: &NodeId| {
            let at = self.val(axis, "axPos");
            matches!(at.as_deref(), Some("b" | "t"))
        };
        match which {
            AxisOf::Category => values.iter().copied().find(|a| lies(a)),
            AxisOf::Value => values.iter().copied().find(|a| !lies(a)),
        }
    }

    fn title(
        &mut self,
        parent: NodeId,
        text: Option<&str>,
        after: &[&str],
    ) -> Result<(), ChartError> {
        let held = self.child(parent, "title");
        if let (Some(title), Some(text)) = (held, text) {
            return self.retitle(title, text);
        }
        let xml = text.map(|text| {
            let paragraphs: String = text
                .lines()
                .map(|line| format!("<a:p><a:r><a:t>{}</a:t></a:r></a:p>", escaped(line)))
                .collect();
            let paragraphs = if paragraphs.is_empty() {
                "<a:p/>".to_owned()
            } else {
                paragraphs
            };
            format!(
                "<c:title><c:tx><c:rich><a:bodyPr/>{paragraphs}</c:rich></c:tx><c:overlay val=\"0\"/></c:title>"
            )
        });
        self.replace(parent, "title", xml.as_deref(), after)
    }

    /// Writes `text` into a title that is there, which keeps its place, its
    /// look and the look of its first line and first words.
    fn retitle(&mut self, title: NodeId, text: &str) -> Result<(), ChartError> {
        let rich = self
            .child(title, "tx")
            .and_then(|tx| self.child(tx, "rich"));
        let rich = match rich {
            Some(rich) => rich,
            None => {
                self.remove_all(title, "tx")?;
                let tx = self.one("<c:tx><c:rich><a:bodyPr/></c:rich></c:tx>")?;
                self.doc.insert(title, 0, tx)?;
                self.child(tx, "rich").ok_or(ChartError::NotAChart)?
            }
        };
        let first = self.child(rich, "p");
        let paragraph_look = first.and_then(|p| self.child(p, "pPr"));
        let run_look = first
            .and_then(|p| self.child(p, "r"))
            .and_then(|r| self.child(r, "rPr"));
        let lines: Vec<&str> = if text.is_empty() {
            vec![""]
        } else {
            text.lines().collect()
        };
        // The old paragraphs' nodes stay readable once they are taken out.
        self.remove_all(rich, "p")?;
        for line in lines {
            let paragraph = self.one(&format!(
                "<a:p><a:r><a:t>{}</a:t></a:r></a:p>",
                escaped(line)
            ))?;
            // In place first: the looks then take the prefixes around it.
            self.place(rich, paragraph, &[])?;
            if let (Some(look), Some(run)) = (run_look, self.child(paragraph, "r")) {
                let look = self.doc.duplicate(look);
                self.doc.insert(run, 0, look)?;
            }
            if let Some(look) = paragraph_look {
                let look = self.doc.duplicate(look);
                self.doc.insert(paragraph, 0, look)?;
            }
        }
        Ok(())
    }

    fn set_part(&mut self, part: &ChartPart) -> Result<(), ChartError> {
        let chart = self.chart()?;
        match part {
            ChartPart::Title { text } => {
                self.title(
                    chart,
                    text.as_deref(),
                    &[
                        "autoTitleDeleted",
                        "pivotFmts",
                        "view3D",
                        "floor",
                        "sideWall",
                        "backWall",
                        "plotArea",
                    ],
                )?;
                let deleted = u8::from(text.is_none());
                let xml = format!("<c:autoTitleDeleted val=\"{deleted}\"/>");
                self.replace(
                    chart,
                    "autoTitleDeleted",
                    Some(&xml),
                    &[
                        "pivotFmts",
                        "view3D",
                        "floor",
                        "sideWall",
                        "backWall",
                        "plotArea",
                    ],
                )
            }
            ChartPart::Legend { at } => {
                // A legend that is there only moves: its entries, layout and
                // text formatting stay.
                let held = self
                    .child(chart, "legend")
                    .and_then(|legend| self.child(legend, "legendPos"));
                if let (Some(position), Some(at)) = (held, at) {
                    let side = match at {
                        LegendAt::Right => "r",
                        LegendAt::Left => "l",
                        LegendAt::Top => "t",
                        LegendAt::Bottom => "b",
                    };
                    self.doc.set_attr(position, plain("val"), side)?;
                    return Ok(());
                }
                let xml = at.map(|at| {
                    let side = match at {
                        LegendAt::Right => "r",
                        LegendAt::Left => "l",
                        LegendAt::Top => "t",
                        LegendAt::Bottom => "b",
                    };
                    format!(
                        "<c:legend><c:legendPos val=\"{side}\"/><c:overlay val=\"0\"/></c:legend>"
                    )
                });
                self.replace(
                    chart,
                    "legend",
                    xml.as_deref(),
                    &["plotVisOnly", "dispBlanksAs", "showDLblsOverMax", "extLst"],
                )
            }
            ChartPart::DataLabels { shown } => {
                let plots = self.plots()?;
                // A surface chart has no place for data labels (21.2.2.204).
                if plots.iter().any(|&p| self.local(p).starts_with("surface")) {
                    return Err(ChartError::Unsupported("labels on a surface chart"));
                }
                for plot in plots {
                    // A series' own labels are kept and shown with the rest;
                    // hiding the labels takes them all away.
                    for series in self.all(plot, "ser") {
                        if !*shown {
                            self.remove_all(series, "dLbls")?;
                        } else if let Some(value) = self
                            .child(series, "dLbls")
                            .and_then(|labels| self.child(labels, "showVal"))
                        {
                            self.doc.set_attr(value, plain("val"), "1")?;
                        }
                    }
                    let flag = u8::from(*shown);
                    let xml = format!(
                        "<c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"{flag}\"/><c:showCatName val=\"0\"/>\
                         <c:showSerName val=\"0\"/><c:showPercent val=\"0\"/><c:showBubbleSize val=\"0\"/></c:dLbls>"
                    );
                    self.replace(
                        plot,
                        "dLbls",
                        Some(&xml),
                        &[
                            "dropLines",
                            "hiLowLines",
                            "upDownBars",
                            "bubble3D",
                            "gapDepth",
                            "gapWidth",
                            "overlap",
                            "serLines",
                            "marker",
                            "smooth",
                            "shape",
                            "firstSliceAng",
                            "bubbleScale",
                            "showNegBubbles",
                            "sizeRepresents",
                            "axId",
                            "extLst",
                        ],
                    )?;
                }
                Ok(())
            }
            ChartPart::Gridlines { shown } => {
                let area = self.area()?;
                let value = self
                    .axis(area, AxisOf::Value)
                    .ok_or(ChartError::Unsupported("it has no value axis"))?;
                if *shown && self.child(value, "majorGridlines").is_some() {
                    return Ok(());
                }
                let xml = shown.then_some("<c:majorGridlines/>");
                self.replace(
                    value,
                    "majorGridlines",
                    xml,
                    &[
                        "minorGridlines",
                        "title",
                        "numFmt",
                        "majorTickMark",
                        "minorTickMark",
                        "tickLblPos",
                        "spPr",
                        "txPr",
                        "crossAx",
                    ],
                )
            }
            ChartPart::AxisTitle { axis, text } => {
                let area = self.area()?;
                let found = self
                    .axis(area, *axis)
                    .ok_or(ChartError::Unsupported("it has no such axis"))?;
                self.title(
                    found,
                    text.as_deref(),
                    &[
                        "numFmt",
                        "majorTickMark",
                        "minorTickMark",
                        "tickLblPos",
                        "spPr",
                        "txPr",
                        "crossAx",
                    ],
                )
            }
        }
    }
}

fn block_is_words(workbook: &Workbook, formula: &str) -> bool {
    workbook
        .range(formula)
        .is_none_or(|cells| cells.iter().flatten().any(|c| matches!(c, Cell::Text(_))))
}

pub(crate) fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn plain(local: &str) -> Name<'_> {
    Name {
        namespace: None,
        prefix: "",
        local,
    }
}

fn open(doc: &mut XmlDoc) -> Result<Chart<'_>, ChartError> {
    let root = doc.root();
    let namespace = doc
        .name(root)
        .namespace
        .filter(|n| n.ends_with("/chart"))
        .ok_or(ChartError::Unsupported(
            "a part that is not a chart Kern changes",
        ))?
        .to_owned();
    let drawing = if namespace.contains("purl.oclc.org") {
        "http://purl.oclc.org/ooxml/drawingml/main"
    } else {
        "http://schemas.openxmlformats.org/drawingml/2006/main"
    }
    .to_owned();
    Ok(Chart {
        doc,
        namespace,
        drawing,
    })
}

/// Writes every cache of the part from the workbook's cells.
pub(crate) fn fill_caches(doc: &mut XmlDoc, workbook: &Workbook) -> Result<(), ChartError> {
    open(doc)?.refresh_all(workbook)
}

/// Changes the chart part `doc` and its `workbook` as `op` says. Says whether
/// the workbook changed; where it did, its bytes replace the part's.
pub fn edit(
    doc: &mut XmlDoc,
    workbook: Option<&mut Workbook>,
    op: &ChartOp,
) -> Result<bool, ChartError> {
    if doc
        .name(doc.root())
        .namespace
        .is_some_and(|n| n.ends_with("/chartex"))
    {
        return newer::edit(doc, workbook, op);
    }
    let mut chart = open(doc)?;
    let needs_book = ChartError::Unsupported("its workbook is missing or cannot be read");
    match op {
        ChartOp::SetCells { cells } => {
            let workbook = workbook.ok_or(needs_book)?;
            let writes: Vec<(String, Option<Cell>)> = cells
                .iter()
                .map(|c| (c.reference.clone(), c.value.clone()))
                .collect();
            workbook.write(&writes)?;
            chart.refresh_covering(workbook, &writes)?;
            Ok(true)
        }
        ChartOp::SetRange { range } => {
            let workbook = workbook.ok_or(needs_book)?;
            let in_columns = chart.block(workbook).map_or(true, |b| b.in_columns);
            // A range that cannot be read would empty every cache.
            if workbook.range(range).is_none() {
                return Err(ChartError::NoCell(range.clone()));
            }
            let block = Block::parse(range, in_columns, workbook)?;
            chart.rebuild(&block, workbook)?;
            Ok(false)
        }
        ChartOp::SwitchRowsColumns => {
            let workbook = workbook.ok_or(needs_book)?;
            let mut block = chart.block(workbook)?;
            block.in_columns = !block.in_columns;
            if block.series_count() > MOST_SERIES {
                return Err(ChartError::Unsupported("that many series"));
            }
            chart.rebuild(&block, workbook)?;
            Ok(false)
        }
        ChartOp::SetKind { kind, stacking } => {
            chart.set_kind(*kind, *stacking)?;
            Ok(false)
        }
        ChartOp::SetStyle { style } => {
            chart.set_style(*style)?;
            Ok(false)
        }
        ChartOp::SetPart(part) => {
            chart.set_part(part)?;
            Ok(false)
        }
    }
}
