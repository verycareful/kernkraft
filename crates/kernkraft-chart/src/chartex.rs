// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The newer chart kinds, a `cx:chartSpace` (MS-ODRAWXML, namespace
//! `drawing/2014/chartex`), read into a model.

use kernkraft_opc::{NodeId, XmlDoc};

use crate::dates::ShortDate;
use crate::model::{Format, TextLook};
use crate::read::Reader;
use crate::read::MOST_CHART_POINTS;
use crate::workbook::{Cell, Workbook};
use crate::ChartError;

const NAMESPACE: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
/// More points than a chart can show.
const MOST_POINTS: usize = 100_000;

/// How a series is laid out (`ST_SeriesLayout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Column,
    ParetoLine,
    Waterfall,
    Funnel,
    BoxWhisker,
    Treemap,
    Sunburst,
    RegionMap,
}

/// One `cx:data`: the categories by level, the nearest to a point first,
/// and the values.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Data {
    pub id: u32,
    pub levels: Vec<Vec<String>>,
    pub values: Vec<Option<f64>>,
    pub format: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DataLabels {
    pub series: bool,
    pub category: bool,
    pub value: bool,
    pub number_format: Option<String>,
    pub look: TextLook,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Binning {
    pub size: Option<f64>,
    pub count: Option<u32>,
    /// Bins hold their upper edge (`intervalClosed="r"`).
    pub closed_right: bool,
    pub underflow: Option<f64>,
    pub overflow: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub layout: Layout,
    pub name: String,
    pub data: u32,
    pub hidden: bool,
    pub format: Format,
    pub points: Vec<(u32, Format)>,
    pub labels: Option<DataLabels>,
    /// A waterfall's totals.
    pub subtotals: Vec<u32>,
    /// A histogram's bins.
    pub binning: Option<Binning>,
    /// Equal categories are summed (a Pareto chart).
    pub aggregation: bool,
    pub quartile_exclusive: bool,
    pub mean_marker: bool,
    pub mean_line: bool,
    pub outliers: bool,
    pub inner_points: bool,
    pub connectors: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Axis {
    /// The gap between categories as a share of a bar, on a category axis.
    pub gap_width: Option<f64>,
    pub is_value: bool,
    pub percentage: bool,
    pub hidden: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub major: Option<f64>,
    pub gridlines: bool,
    pub number_format: Option<String>,
    pub look: TextLook,
    pub title: Option<Title>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Title {
    /// Empty where the file gives no words.
    pub words: String,
    pub look: TextLook,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartEx {
    pub title: Option<Title>,
    pub legend: Option<TextLook>,
    pub data: Vec<Data>,
    pub series: Vec<Series>,
    pub axes: Vec<Axis>,
    pub space: Format,
    pub plot: Format,
    pub look: TextLook,
}

impl ChartEx {
    pub fn data(&self, id: u32) -> Option<&Data> {
        self.data.iter().find(|d| d.id == id)
    }
}

impl Reader<'_> {
    fn ex_flag(&self, node: NodeId, name: &str, otherwise: bool) -> bool {
        self.attr(node, name)
            .map_or(otherwise, |v| matches!(v, "1" | "true"))
    }

    fn ex_number(&self, node: NodeId, name: &str) -> Option<f64> {
        self.attr(node, name)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
    }

    /// The words of a `tx`, from its stored value or its rich text.
    fn ex_words(&self, node: NodeId) -> Result<Option<(String, TextLook)>, ChartError> {
        let Some(tx) = self.child(node, "tx") else {
            return Ok(None);
        };
        if let Some(data) = self.child(tx, "txData") {
            let words = self.child(data, "v").map(|v| self.doc.text(v));
            return Ok(words.map(|w| (w, TextLook::default())));
        }
        let Some(rich) = self.child(tx, "rich") else {
            return Ok(None);
        };
        let paragraphs = self.paragraphs(rich)?;
        let look = paragraphs
            .iter()
            .flatten()
            .next()
            .map(|r| r.1.clone())
            .unwrap_or_default();
        let words = paragraphs
            .iter()
            .map(|p| p.iter().map(|r| r.0.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(Some((words, look)))
    }

    /// The points of one `lvl`, by their index.
    fn ex_level(&self, level: NodeId) -> Vec<Option<String>> {
        let count = self
            .attr(level, "ptCount")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(MOST_POINTS);
        let mut out = vec![None; self.grant(count)];
        for point in self.all(level, "pt") {
            let index = self
                .attr(point, "idx")
                .and_then(|i| i.parse::<usize>().ok());
            if let Some(slot) = index.and_then(|i| out.get_mut(i)) {
                *slot = Some(self.doc.text(point));
            }
        }
        out
    }

    /// The cells a dimension's formula names, column by column, where the
    /// part keeps no levels of its own.
    fn ex_cells(&self, dimension: NodeId) -> Option<Vec<Vec<Option<String>>>> {
        let formula = self.doc.text(self.child(dimension, "f")?);
        let columns = self.workbook?.columns(&formula)?;
        Some(
            columns
                .into_iter()
                .map(|column| {
                    column
                        .into_iter()
                        .map(|c| {
                            c.map(|c| match c {
                                Cell::Number(n) => n.to_string(),
                                Cell::Text(t) => t,
                            })
                        })
                        .collect()
                })
                .collect(),
        )
    }

    fn ex_data(&self, node: NodeId) -> Data {
        let mut data = Data {
            id: self
                .attr(node, "id")
                .and_then(|i| i.parse().ok())
                .unwrap_or(0),
            ..Data::default()
        };
        for dimension in self.children(node) {
            let levels = self.all(dimension, "lvl");
            match self.name(dimension) {
                "strDim" => {
                    let columns = if levels.is_empty() {
                        // The workbook's columns run from the top level.
                        let mut columns = self.ex_cells(dimension).unwrap_or_default();
                        columns.reverse();
                        columns
                    } else {
                        levels.iter().map(|&l| self.ex_level(l)).collect()
                    };
                    data.levels = columns
                        .into_iter()
                        .map(|l| l.into_iter().map(Option::unwrap_or_default).collect())
                        .collect();
                }
                "numDim" => {
                    let points = match levels.first() {
                        Some(&level) => {
                            data.format =
                                self.attr(level, "formatCode").map(|code| self.code(code));
                            self.ex_level(level)
                        }
                        None => self
                            .ex_cells(dimension)
                            .and_then(|c| c.into_iter().next())
                            .unwrap_or_default(),
                    };
                    data.values = points
                        .into_iter()
                        .map(|p| {
                            p.and_then(|p| p.trim().parse::<f64>().ok())
                                .filter(|v| v.is_finite())
                        })
                        .collect();
                }
                _ => {}
            }
        }
        data
    }

    fn ex_labels(&self, node: NodeId) -> Result<DataLabels, ChartError> {
        let visibility = self.child(node, "visibility");
        let shown = |name: &str| visibility.is_some_and(|v| self.ex_flag(v, name, false));
        Ok(DataLabels {
            series: shown("seriesName"),
            category: shown("categoryName"),
            value: shown("value"),
            number_format: self
                .child(node, "numFmt")
                .and_then(|f| self.attr(f, "formatCode"))
                .map(|code| self.code(code)),
            look: self.look(node)?,
        })
    }

    fn ex_series(&self, node: NodeId) -> Result<Option<Series>, ChartError> {
        let layout = match self.attr(node, "layoutId") {
            Some("clusteredColumn") => Layout::Column,
            Some("paretoLine") => Layout::ParetoLine,
            Some("waterfall") => Layout::Waterfall,
            Some("funnel") => Layout::Funnel,
            Some("boxWhisker") => Layout::BoxWhisker,
            Some("treemap") => Layout::Treemap,
            Some("sunburst") => Layout::Sunburst,
            Some("regionMap") => Layout::RegionMap,
            _ => return Ok(None),
        };
        let data = self
            .child(node, "dataId")
            .and_then(|d| self.attr(d, "val"))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let mut series = Series {
            layout,
            name: self.ex_words(node)?.map(|w| w.0).unwrap_or_default(),
            data,
            hidden: self.ex_flag(node, "hidden", false),
            format: self.format(node)?,
            points: Vec::new(),
            labels: self
                .child(node, "dataLabels")
                .map(|l| self.ex_labels(l))
                .transpose()?,
            subtotals: Vec::new(),
            binning: None,
            aggregation: false,
            quartile_exclusive: true,
            mean_marker: true,
            mean_line: false,
            outliers: true,
            inner_points: false,
            connectors: false,
        };
        for point in self.all(node, "dataPt") {
            if let Some(index) = self.attr(point, "idx").and_then(|i| i.parse().ok()) {
                series.points.push((index, self.format(point)?));
            }
        }
        let Some(layout) = self.child(node, "layoutPr") else {
            return Ok(Some(series));
        };
        for node in self.children(layout) {
            match self.name(node) {
                "subtotals" => {
                    series.subtotals = self
                        .all(node, "idx")
                        .into_iter()
                        .filter_map(|i| self.attr(i, "val").and_then(|v| v.parse().ok()))
                        .collect();
                }
                "binning" => {
                    let number = |name: &str| {
                        self.child(node, name)
                            .and_then(|c| self.attr(c, "val"))
                            .and_then(|v| v.parse::<f64>().ok())
                            .filter(|v| v.is_finite())
                    };
                    series.binning = Some(Binning {
                        size: number("binSize"),
                        count: number("binCount").map(|n| n.clamp(1.0, 1000.0) as u32),
                        closed_right: self.attr(node, "intervalClosed") != Some("l"),
                        underflow: self.ex_number(node, "underflow"),
                        overflow: self.ex_number(node, "overflow"),
                    });
                }
                "aggregation" => series.aggregation = true,
                "statistics" => {
                    series.quartile_exclusive =
                        self.attr(node, "quartileMethod") != Some("inclusive");
                }
                "visibility" => {
                    series.mean_marker = self.ex_flag(node, "meanMarker", true);
                    series.mean_line = self.ex_flag(node, "meanLine", false);
                    series.outliers = self.ex_flag(node, "outliers", true);
                    series.inner_points = self.ex_flag(node, "nonoutliers", false);
                    series.connectors = self.ex_flag(node, "connectorLines", false);
                }
                _ => {}
            }
        }
        Ok(Some(series))
    }

    fn ex_axis(&self, node: NodeId) -> Result<Axis, ChartError> {
        let category = self.child(node, "catScaling");
        let value = self.child(node, "valScaling");
        Ok(Axis {
            gap_width: category.and_then(|c| self.ex_number(c, "gapWidth")),
            is_value: value.is_some(),
            percentage: self
                .child(node, "units")
                .is_some_and(|u| self.attr(u, "unit") == Some("percentage")),
            hidden: self.ex_flag(node, "hidden", false),
            min: value.and_then(|v| self.ex_number(v, "min")),
            max: value.and_then(|v| self.ex_number(v, "max")),
            major: value.and_then(|v| self.ex_number(v, "majorUnit")),
            gridlines: self.child(node, "majorGridlines").is_some(),
            number_format: self
                .child(node, "numFmt")
                .and_then(|f| self.attr(f, "formatCode"))
                .map(|code| self.code(code)),
            look: self.look(node)?,
            title: self.ex_title(node)?,
        })
    }

    /// The `title` of the chart or of an axis.
    fn ex_title(&self, node: NodeId) -> Result<Option<Title>, ChartError> {
        let Some(title) = self.child(node, "title") else {
            return Ok(None);
        };
        let (words, look) = self.ex_words(title)?.unwrap_or_default();
        Ok(Some(Title {
            words,
            look: look.over(&self.look(title)?),
        }))
    }

    fn chartex(&self) -> Result<ChartEx, ChartError> {
        let root = self.doc.root();
        let is_chart =
            self.name(root) == "chartSpace" && self.doc.name(root).namespace == Some(NAMESPACE);
        let chart = self.child(root, "chart").filter(|_| is_chart);
        let (Some(chart), Some(data)) = (chart, self.child(root, "chartData")) else {
            return Err(ChartError::NotAChart);
        };
        let area = self.child(chart, "plotArea").ok_or(ChartError::NotAChart)?;
        let region = self
            .child(area, "plotAreaRegion")
            .ok_or(ChartError::NotAChart)?;
        let title = self.ex_title(chart)?;
        let mut model = ChartEx {
            title,
            legend: self
                .child(chart, "legend")
                .map(|l| self.look(l))
                .transpose()?,
            data: self
                .all(data, "data")
                .into_iter()
                .map(|d| self.ex_data(d))
                .collect(),
            series: Vec::new(),
            axes: Vec::new(),
            space: self.format(root)?,
            plot: self.format(region)?,
            look: self.look(root)?,
        };
        for series in self.all(region, "series") {
            model.series.extend(self.ex_series(series)?);
        }
        for axis in self.all(area, "axis") {
            model.axes.push(self.ex_axis(axis)?);
        }
        Ok(model)
    }
}

/// The chart a `cx:chartSpace` part describes, with `dates` as for
/// [`crate::read`].
pub fn read_ex(
    doc: &XmlDoc,
    workbook: Option<&Workbook>,
    dates: Option<&ShortDate>,
) -> Result<ChartEx, ChartError> {
    Reader {
        doc,
        workbook,
        dates,
        points: std::cell::Cell::new(MOST_CHART_POINTS),
    }
    .chartex()
}
