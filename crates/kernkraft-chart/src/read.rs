// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a `chartSpace` (ECMA-376 Part 1, 21.2).

use kernkraft_drawing::{alternate_children, Colour, Fill, Line};
use kernkraft_opc::{NodeId, XmlDoc};

use crate::dates::{ShortDate, SYSTEM_DATE};
use crate::format;
use crate::model::*;
use crate::workbook::{Cell, Workbook};
use crate::ChartError;

/// The namespaces of `chartSpace`, transitional and strict.
const CHART: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/chart",
    "http://purl.oclc.org/ooxml/drawingml/chart",
];
/// More points than a chart can show, so that a file cannot ask for any
/// amount of memory.
const MOST_POINTS: usize = 100_000;
/// The points of all a chart's caches together: ten of the longest series.
pub(crate) const MOST_CHART_POINTS: usize = 1_000_000;
/// `ST_GapAmount`'s default (21.2.3.11).
const GAP_WIDTH: f64 = 150.0;
/// The angle of view a perspective view gives none (CT_Perspective).
const PERSPECTIVE: f64 = 30.0;
/// `ST_HoleSize`'s default (21.2.3.15).
const HOLE: f64 = 10.0;
/// `ST_SecondPieSize`'s default (21.2.3.35).
const SECOND_SIZE: f64 = 75.0;
/// Size units of a `defRPr` to a point (21.1.2.3.9).
const SIZE_UNITS: f64 = 100.0;
/// Parts of a degree in `ST_Angle`.
const ANGLE_UNITS: f64 = 60_000.0;

pub(crate) struct Reader<'a> {
    pub(crate) doc: &'a XmlDoc,
    pub(crate) workbook: Option<&'a Workbook>,
    pub(crate) dates: Option<&'a ShortDate>,
    /// The points the chart's caches may still ask for, together.
    pub(crate) points: std::cell::Cell<usize>,
}

/// The style a chart that names none takes (21.2.2.168).
const STYLE: u32 = 2;

impl<'a> Reader<'a> {
    /// A number format code as it is shown on this system.
    pub(crate) fn code(&self, code: &str) -> String {
        match self.dates {
            Some(dates) => dates.localise(code).into_owned(),
            None => code.to_owned(),
        }
    }

    pub(crate) fn name(&self, node: NodeId) -> &'a str {
        self.doc.name(node).local
    }

    pub(crate) fn children(&self, node: NodeId) -> Vec<NodeId> {
        alternate_children(self.doc, node, &[])
    }

    pub(crate) fn all(&self, node: NodeId, name: &str) -> Vec<NodeId> {
        self.children(node)
            .into_iter()
            .filter(|&c| self.name(c) == name)
            .collect()
    }

    pub(crate) fn child(&self, node: NodeId, name: &str) -> Option<NodeId> {
        self.children(node)
            .into_iter()
            .find(|&c| self.name(c) == name)
    }

    fn path(&self, node: NodeId, names: &[&str]) -> Option<NodeId> {
        names.iter().try_fold(node, |at, name| self.child(at, name))
    }

    pub(crate) fn attr(&self, node: NodeId, name: &str) -> Option<&'a str> {
        self.doc.attr(node, None, name)
    }

    /// The `val` of the child `name`.
    fn val(&self, node: NodeId, name: &str) -> Option<&'a str> {
        self.child(node, name).and_then(|c| self.attr(c, "val"))
    }

    fn number(&self, node: NodeId, name: &str) -> Option<f64> {
        self.val(node, name)
            .and_then(|v| v.trim_end_matches('%').parse::<f64>().ok())
            .filter(|v| v.is_finite())
    }

    fn integer(&self, node: NodeId, name: &str) -> Option<u32> {
        self.val(node, name).and_then(|v| v.parse().ok())
    }

    /// A `CT_Boolean` child: absent is `otherwise`, and present with no `val`
    /// is true (21.2.3.1).
    fn flag(&self, node: NodeId, name: &str, otherwise: bool) -> bool {
        self.child(node, name).map_or(otherwise, |c| {
            !matches!(self.attr(c, "val"), Some("0" | "false"))
        })
    }

    pub(crate) fn format(&self, node: NodeId) -> Result<Format, ChartError> {
        let Some(properties) = self.child(node, "spPr") else {
            return Ok(Format::default());
        };
        let line = self
            .child(properties, "ln")
            .map(|ln| Line::read(self.doc, ln))
            .transpose()?;
        Ok(Format {
            fill: Fill::inside(self.doc, properties)?,
            line,
        })
    }

    fn run_look(&self, properties: NodeId) -> Result<TextLook, ChartError> {
        let flag = |name: &str| {
            self.attr(properties, name)
                .map(|v| matches!(v, "1" | "true"))
        };
        let colour = match self.child(properties, "solidFill") {
            Some(fill) => Colour::inside(self.doc, fill)?,
            None => None,
        };
        Ok(TextLook {
            size: self
                .attr(properties, "sz")
                .and_then(|v| v.parse::<f64>().ok())
                .map(|v| v / SIZE_UNITS),
            bold: flag("b"),
            italic: flag("i"),
            colour,
            typeface: self
                .child(properties, "latin")
                .and_then(|l| self.attr(l, "typeface"))
                .map(str::to_owned),
            rotation: None,
        })
    }

    /// The look a text body (`txPr` or `rich`) gives.
    fn body_look(&self, body: NodeId) -> Result<TextLook, ChartError> {
        let mut look = match self.path(body, &["p", "pPr", "defRPr"]) {
            Some(properties) => self.run_look(properties)?,
            None => TextLook::default(),
        };
        look.rotation = self
            .child(body, "bodyPr")
            .and_then(|b| self.attr(b, "rot"))
            .and_then(|r| r.parse::<f64>().ok())
            .map(|r| r / ANGLE_UNITS)
            // PowerPoint writes -1000 degrees for "choose".
            .filter(|r| r.abs() <= 360.0);
        Ok(look)
    }

    pub(crate) fn look(&self, node: NodeId) -> Result<TextLook, ChartError> {
        match self.child(node, "txPr") {
            Some(body) => self.body_look(body),
            None => Ok(TextLook::default()),
        }
    }

    pub(crate) fn paragraphs(
        &self,
        body: NodeId,
    ) -> Result<Vec<Vec<(String, TextLook)>>, ChartError> {
        let mut paragraphs = Vec::new();
        for p in self.all(body, "p") {
            let base = match self.path(p, &["pPr", "defRPr"]) {
                Some(properties) => self.run_look(properties)?,
                None => TextLook::default(),
            };
            let mut runs = Vec::new();
            for run in self.children(p) {
                if !matches!(self.name(run), "r" | "fld") {
                    continue;
                }
                let text = self.child(run, "t").map(|t| self.doc.text(t));
                let look = match self.child(run, "rPr") {
                    Some(properties) => self.run_look(properties)?.over(&base),
                    None => base.clone(),
                };
                runs.push((text.unwrap_or_default(), look));
            }
            paragraphs.push(runs);
        }
        Ok(paragraphs)
    }

    fn manual(&self, node: NodeId) -> Option<Manual> {
        let manual = self.path(node, &["layout", "manualLayout"])?;
        Some(Manual {
            x: self.number(manual, "x"),
            y: self.number(manual, "y"),
            width: self.number(manual, "w"),
            height: self.number(manual, "h"),
            inner: self.val(manual, "layoutTarget") == Some("inner"),
        })
    }

    /// `wanted` points, or what is left of the chart's budget. Each cache
    /// says its own count, so a small part of many series could ask for
    /// gigabytes.
    pub(crate) fn grant(&self, wanted: usize) -> usize {
        let granted = wanted.min(self.points.get());
        self.points.set(self.points.get() - granted);
        granted
    }

    /// The points of a `strCache`, `numCache`, `strLit` or `numLit`.
    fn cache(&self, cache: NodeId) -> Vec<Option<String>> {
        let points = self.all(cache, "pt");
        let index = |p: NodeId| self.attr(p, "idx").and_then(|i| i.parse::<usize>().ok());
        let count = self
            .integer(cache, "ptCount")
            .map(|n| n as usize)
            .unwrap_or_else(|| {
                points
                    .iter()
                    .filter_map(|&p| index(p))
                    .max()
                    .map_or(0, |m| m + 1)
            })
            .min(MOST_POINTS);
        let mut out = vec![None; self.grant(count)];
        for point in points {
            if let Some(slot) = index(point).and_then(|i| out.get_mut(i)) {
                *slot = self.child(point, "v").map(|v| self.doc.text(v));
            }
        }
        out
    }

    /// The values of a data source (`cat`, `val`, `tx`, ...) with the number
    /// format of its cache: from the cache, the literal, or else the
    /// workbook's cells.
    fn source(&self, node: NodeId) -> (Vec<Option<String>>, bool, Option<String>) {
        for kind in ["numRef", "strRef", "multiLvlStrRef", "numLit", "strLit"] {
            let Some(reference) = self.child(node, kind) else {
                continue;
            };
            let numbers = kind.starts_with("num");
            let cache = if kind.ends_with("Lit") {
                Some(reference)
            } else {
                self.child(reference, "numCache")
                    .or_else(|| self.child(reference, "strCache"))
                    .or_else(|| self.child(reference, "multiLvlStrCache"))
            };
            if let Some(cache) = cache {
                let code = self
                    .child(cache, "formatCode")
                    .map(|c| self.code(&self.doc.text(c)));
                // Of several levels of categories, the first is the nearest
                // to the axis.
                let level = self.child(cache, "lvl");
                let points = match level {
                    Some(level) => {
                        let mut out = self.cache(level);
                        let count = self.integer(cache, "ptCount").unwrap_or(0) as usize;
                        let more = count.min(MOST_POINTS).saturating_sub(out.len());
                        out.resize(out.len() + self.grant(more), None);
                        out
                    }
                    None => self.cache(cache),
                };
                return (points, numbers, code);
            }
            let cells = self
                .child(reference, "f")
                .map(|f| self.doc.text(f))
                .and_then(|f| self.workbook?.range(&f));
            if let Some(cells) = cells {
                let numbers = cells.iter().flatten().all(|c| matches!(c, Cell::Number(_)));
                let points = cells
                    .into_iter()
                    .map(|c| {
                        c.map(|c| match c {
                            Cell::Number(n) => n.to_string(),
                            Cell::Text(t) => t,
                        })
                    })
                    .collect();
                return (points, numbers, None);
            }
        }
        (Vec::new(), false, None)
    }

    fn numbers(&self, node: NodeId, name: &str) -> (Vec<Option<f64>>, Option<String>) {
        let Some(node) = self.child(node, name) else {
            return (Vec::new(), None);
        };
        let (points, _, code) = self.source(node);
        let numbers = points
            .into_iter()
            .map(|p| p.and_then(|p| p.trim().parse::<f64>().ok().filter(|v| v.is_finite())))
            .collect();
        (numbers, code)
    }

    fn labels(&self, node: NodeId) -> Result<Labels, ChartError> {
        let place = self.val(node, "dLblPos").map(|v| match v {
            "ctr" => LabelPlace::Centre,
            "inEnd" => LabelPlace::InsideEnd,
            "inBase" => LabelPlace::InsideBase,
            "outEnd" => LabelPlace::OutsideEnd,
            "t" => LabelPlace::Above,
            "b" => LabelPlace::Below,
            "l" => LabelPlace::Left,
            "r" => LabelPlace::Right,
            _ => LabelPlace::Best,
        });
        let text = match self.path(node, &["tx", "rich"]) {
            Some(rich) => Some(
                self.paragraphs(rich)?
                    .iter()
                    .map(|p| p.iter().map(|r| r.0.as_str()).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            None => None,
        };
        Ok(Labels {
            value: self.flag(node, "showVal", false),
            category: self.flag(node, "showCatName", false),
            series: self.flag(node, "showSerName", false),
            percent: self.flag(node, "showPercent", false),
            bubble_size: self.flag(node, "showBubbleSize", false),
            key: self.flag(node, "showLegendKey", false),
            deleted: self.flag(node, "delete", false),
            place,
            number_format: self
                .child(node, "numFmt")
                .filter(|&f| !matches!(self.attr(f, "sourceLinked"), Some("1" | "true")))
                .and_then(|f| self.attr(f, "formatCode"))
                .map(|code| self.code(code)),
            separator: self.child(node, "separator").map(|s| self.doc.text(s)),
            text,
            look: self.look(node)?,
            format: self.format(node)?,
        })
    }

    fn marker(&self, node: NodeId) -> Result<Option<Marker>, ChartError> {
        let Some(marker) = self.child(node, "marker") else {
            return Ok(None);
        };
        Ok(Some(Marker {
            symbol: self.val(marker, "symbol").map(str::to_owned),
            size: self.number(marker, "size"),
            format: self.format(marker)?,
        }))
    }

    fn trendline(&self, node: NodeId) -> Result<Trendline, ChartError> {
        let kind = match self.val(node, "trendlineType") {
            Some("exp") => TrendKind::Exponential,
            Some("log") => TrendKind::Logarithmic,
            Some("power") => TrendKind::Power,
            Some("poly") => TrendKind::Polynomial(self.integer(node, "order").unwrap_or(2)),
            Some("movingAvg") => {
                TrendKind::MovingAverage(self.integer(node, "period").unwrap_or(2))
            }
            _ => TrendKind::Linear,
        };
        Ok(Trendline {
            kind,
            name: self.child(node, "name").map(|n| self.doc.text(n)),
            forward: self.number(node, "forward").unwrap_or(0.0),
            backward: self.number(node, "backward").unwrap_or(0.0),
            intercept: self.number(node, "intercept"),
            show_equation: self.flag(node, "dispEq", false),
            show_r_squared: self.flag(node, "dispRSqr", false),
            format: self.format(node)?,
        })
    }

    fn error_bars(&self, node: NodeId, horizontal: bool) -> Result<ErrorBars, ChartError> {
        let value = self.number(node, "val").unwrap_or(0.0);
        let amount = match self.val(node, "errValType") {
            Some("percentage") => ErrorAmount::Percent(value),
            Some("stdDev") => ErrorAmount::Deviations(value),
            Some("stdErr") => ErrorAmount::StandardError,
            Some("cust") => ErrorAmount::Custom {
                plus: self.numbers(node, "plus").0,
                minus: self.numbers(node, "minus").0,
            },
            _ => ErrorAmount::Fixed(value),
        };
        let side = self.val(node, "errBarType").unwrap_or("both");
        Ok(ErrorBars {
            // Without `errDir`, bars run along the value axis.
            along_x: self.val(node, "errDir") == Some(if horizontal { "y" } else { "x" }),
            plus: side != "minus",
            minus: side != "plus",
            amount,
            cap: !self.flag(node, "noEndCap", false),
            format: self.format(node)?,
        })
    }

    fn series(&self, node: NodeId, horizontal: bool) -> Result<Series, ChartError> {
        let name = self.child(node, "tx").and_then(|tx| {
            if let Some(v) = self.child(tx, "v") {
                return Some(self.doc.text(v));
            }
            let words: Vec<String> = self.source(tx).0.into_iter().flatten().collect();
            (!words.is_empty()).then(|| words.join(" "))
        });
        let mut series = Series {
            index: self.integer(node, "idx").unwrap_or(0),
            order: self.integer(node, "order").unwrap_or(0),
            name,
            format: self.format(node)?,
            marker: self.marker(node)?,
            smooth: self.flag(node, "smooth", false),
            invert_if_negative: self.flag(node, "invertIfNegative", false),
            explosion: self.number(node, "explosion").unwrap_or(0.0),
            ..Series::default()
        };
        if let Some(categories) = self.child(node, "cat").or_else(|| self.child(node, "xVal")) {
            let (points, numbers, code) = self.source(categories);
            series.category_numbers = points
                .iter()
                .map(|p| {
                    p.as_deref()
                        .filter(|_| numbers)
                        .and_then(|p| p.trim().parse::<f64>().ok())
                        .filter(|v| v.is_finite())
                })
                .collect();
            series.categories = points
                .into_iter()
                .zip(&series.category_numbers)
                .map(|(text, number)| match (number, &code) {
                    (Some(n), Some(code)) => Some(format::number(code, *n, false).text),
                    (Some(n), None) => Some(format::general(*n)),
                    _ => text,
                })
                .collect();
            series.category_format = code;
        }
        let (values, code) = if self.child(node, "yVal").is_some() {
            series.x_values = series.category_numbers.clone();
            self.numbers(node, "yVal")
        } else {
            self.numbers(node, "val")
        };
        series.values = values;
        series.value_format = code;
        series.sizes = self.numbers(node, "bubbleSize").0;
        for point in self.all(node, "dPt") {
            series.points.push(Point {
                index: self.integer(point, "idx").unwrap_or(0),
                format: self.format(point)?,
                marker: self.marker(point)?,
                explosion: self.number(point, "explosion"),
                invert_if_negative: self
                    .child(point, "invertIfNegative")
                    .map(|_| self.flag(point, "invertIfNegative", false)),
            });
        }
        if let Some(labels) = self.child(node, "dLbls") {
            series.labels = Some(self.labels(labels)?);
            for one in self.all(labels, "dLbl") {
                let index = self.integer(one, "idx").unwrap_or(0);
                series.point_labels.push((index, self.labels(one)?));
            }
        }
        for trend in self.all(node, "trendline") {
            series.trendlines.push(self.trendline(trend)?);
        }
        for bars in self.all(node, "errBars") {
            series.error_bars.push(self.error_bars(bars, horizontal)?);
        }
        Ok(series)
    }

    fn lines(&self, node: NodeId, name: &str) -> Result<Option<Format>, ChartError> {
        self.child(node, name).map(|c| self.format(c)).transpose()
    }

    /// The points of a pie's second plot, as `splitType` picks them
    /// (21.2.3.40).
    fn second_pie(&self, node: NodeId, series: &Series) -> Vec<usize> {
        let count = series.values.len();
        let value = |i: usize| series.values[i].unwrap_or(0.0).abs();
        let total: f64 = (0..count).map(value).sum();
        let at = self.number(node, "splitPos");
        let below = |limit: f64| (0..count).filter(|&i| value(i) < limit).collect();
        match (self.val(node, "splitType"), at) {
            (Some("val"), Some(at)) => below(at),
            (Some("percent"), Some(at)) => below(total * at / 100.0),
            (Some("cust"), _) => self
                .child(node, "custSplit")
                .map(|list| {
                    self.all(list, "secondPiePt")
                        .into_iter()
                        .filter_map(|p| self.attr(p, "val")?.parse().ok())
                        .filter(|&i| i < count)
                        .collect()
                })
                .unwrap_or_default(),
            // By position, which by default is the last third, rounded up.
            (_, at) => {
                // A whole number of points.
                let last = at.map_or(count.div_ceil(3), |a| a.max(0.0) as usize);
                (count.saturating_sub(last)..count).collect()
            }
        }
    }

    fn group(&self, node: NodeId) -> Result<Option<Group>, ChartError> {
        let element = self.name(node);
        let Some(kind) = element.strip_suffix("Chart") else {
            return Ok(None);
        };
        let (kind, three_d) = match kind.strip_suffix("3D") {
            Some(flat) => (flat, true),
            None => (kind, false),
        };
        let plot = match kind {
            "bar" => Plot::Bar,
            "line" => Plot::Line,
            "area" => Plot::Area,
            "pie" => Plot::Pie,
            "doughnut" => Plot::Doughnut,
            "ofPie" => Plot::OfPie {
                bar: self.val(node, "ofPieType") == Some("bar"),
            },
            "scatter" => Plot::Scatter,
            "bubble" => Plot::Bubble,
            "radar" => Plot::Radar,
            "stock" => Plot::Stock,
            "surface" => Plot::Surface,
            _ => return Ok(None),
        };
        let horizontal = plot == Plot::Bar && self.val(node, "barDir") == Some("bar");
        let grouping = match self.val(node, "grouping") {
            Some("clustered") => Grouping::Clustered,
            Some("stacked") => Grouping::Stacked,
            Some("percentStacked") => Grouping::PercentStacked,
            // `CT_BarGrouping`'s default (21.2.3.4).
            None if plot == Plot::Bar => Grouping::Clustered,
            _ => Grouping::Standard,
        };
        let style = self.val(node, "scatterStyle");
        let radar = self.val(node, "radarStyle");
        let mut series = Vec::new();
        for one in self.all(node, "ser") {
            series.push(self.series(one, horizontal)?);
        }
        series.sort_by_key(|s| s.order);
        let up_down = match self.child(node, "upDownBars") {
            Some(bars) => Some((
                self.lines(bars, "upBars")?.unwrap_or_default(),
                self.lines(bars, "downBars")?.unwrap_or_default(),
            )),
            None => None,
        };
        let second = match series.first() {
            Some(first) if matches!(plot, Plot::OfPie { .. }) => self.second_pie(node, first),
            _ => Vec::new(),
        };
        Ok(Some(Group {
            plot,
            three_d: three_d || self.flag(node, "bubble3D", false) && plot != Plot::Bubble,
            grouping,
            horizontal,
            vary_colours: self.flag(node, "varyColors", false),
            // A width below none would place bars nowhere (`ST_GapAmount`).
            gap_width: self
                .number(node, "gapWidth")
                .unwrap_or(GAP_WIDTH)
                .clamp(0.0, 500.0),
            gap_depth: self.number(node, "gapDepth").unwrap_or(GAP_WIDTH),
            overlap: self.number(node, "overlap").unwrap_or(0.0),
            first_slice: self.number(node, "firstSliceAng").unwrap_or(0.0),
            hole: self.number(node, "holeSize").unwrap_or(HOLE),
            bubble_scale: self.number(node, "bubbleScale").unwrap_or(100.0),
            second,
            second_size: self.number(node, "secondPieSize").unwrap_or(SECOND_SIZE),
            markers: match plot {
                Plot::Line => self.flag(node, "marker", false),
                Plot::Radar => radar == Some("marker"),
                _ => !matches!(style, Some("line" | "smooth" | "none")),
            },
            lines: !matches!(style, Some("marker" | "none")),
            filled: radar == Some("filled"),
            wireframe: self.flag(node, "wireframe", false),
            shape: self.val(node, "shape").unwrap_or("box").to_owned(),
            labels: match self.child(node, "dLbls") {
                Some(labels) => Some(self.labels(labels)?),
                None => None,
            },
            axes: self
                .all(node, "axId")
                .iter()
                .filter_map(|&a| self.attr(a, "val")?.parse().ok())
                .collect(),
            series,
            drop_lines: self.lines(node, "dropLines")?,
            high_low_lines: self.lines(node, "hiLowLines")?,
            up_down_bars: up_down,
            series_lines: self.lines(node, "serLines")?,
        }))
    }

    fn title(&self, node: NodeId) -> Result<Title, ChartError> {
        let rich = self.path(node, &["tx", "rich"]);
        let mut paragraphs = match rich {
            Some(rich) => self.paragraphs(rich)?,
            None => Vec::new(),
        };
        let look = match rich {
            Some(rich) => self.body_look(rich)?.over(&self.look(node)?),
            None => self.look(node)?,
        };
        if rich.is_none() {
            if let Some(tx) = self.child(node, "tx") {
                let words: Vec<String> = self.source(tx).0.into_iter().flatten().collect();
                if !words.is_empty() {
                    paragraphs = vec![vec![(words.join(" "), look.clone())]];
                }
            }
        }
        Ok(Title {
            paragraphs,
            look,
            format: self.format(node)?,
            manual: self.manual(node),
            overlay: self.flag(node, "overlay", false),
        })
    }

    fn axis(&self, node: NodeId) -> Result<Option<Axis>, ChartError> {
        let kind = match self.name(node) {
            "valAx" => AxisKind::Value,
            "catAx" => AxisKind::Category,
            "dateAx" => AxisKind::Date,
            "serAx" => AxisKind::Series,
            _ => return Ok(None),
        };
        let scaling = self.child(node, "scaling");
        let scaled = |name: &str| scaling.and_then(|s| self.number(s, name));
        let mark = |name: &str| match self.val(node, name) {
            Some("none") => TickMark::None,
            Some("in") => TickMark::In,
            Some("out") => TickMark::Out,
            // `CT_TickMark`'s default (21.2.3.48).
            _ => TickMark::Cross,
        };
        let number = self.child(node, "numFmt");
        let skip = |name: &str| {
            self.integer(node, name)
                .filter(|&n| n > 0)
                .map(|n| n as usize)
        };
        let unit = self.child(node, "dispUnits").and_then(|u| {
            let named = self.val(u, "builtInUnit").and_then(|name| {
                let power = match name {
                    "hundreds" => 2,
                    "thousands" => 3,
                    "tenThousands" => 4,
                    "hundredThousands" => 5,
                    "millions" => 6,
                    "tenMillions" => 7,
                    "hundredMillions" => 8,
                    "billions" => 9,
                    "trillions" => 12,
                    _ => return None,
                };
                Some(10f64.powi(power))
            });
            named.or_else(|| self.number(u, "custUnit").filter(|&v| v > 0.0))
        });
        Ok(Some(Axis {
            id: self.integer(node, "axId").unwrap_or(0),
            kind,
            side: match self.val(node, "axPos") {
                Some("l") => Side::Left,
                Some("t") => Side::Top,
                Some("r") => Side::Right,
                _ => Side::Bottom,
            },
            deleted: self.flag(node, "delete", false),
            reversed: scaling.and_then(|s| self.val(s, "orientation")) == Some("maxMin"),
            min: scaled("min"),
            max: scaled("max"),
            log_base: scaled("logBase"),
            major: self.number(node, "majorUnit"),
            minor: self.number(node, "minorUnit"),
            base_unit: self.val(node, "baseTimeUnit").map(str::to_owned),
            crosses: match (self.number(node, "crossesAt"), self.val(node, "crosses")) {
                (Some(at), _) => Crosses::At(at),
                (None, Some("min")) => Crosses::Minimum,
                (None, Some("max")) => Crosses::Maximum,
                _ => Crosses::AutoZero,
            },
            cross_axis: self.integer(node, "crossAx").unwrap_or(0),
            between: self.val(node, "crossBetween") != Some("midCat"),
            number_format: number
                .and_then(|n| self.attr(n, "formatCode"))
                .map(|code| self.code(code)),
            source_linked: number
                .is_some_and(|n| matches!(self.attr(n, "sourceLinked"), Some("1" | "true"))),
            major_gridlines: self.lines(node, "majorGridlines")?,
            minor_gridlines: self.lines(node, "minorGridlines")?,
            major_mark: mark("majorTickMark"),
            minor_mark: mark("minorTickMark"),
            no_labels: self.val(node, "tickLblPos") == Some("none"),
            labels_low: self.val(node, "tickLblPos") == Some("low"),
            labels_high: self.val(node, "tickLblPos") == Some("high"),
            label_skip: skip("tickLblSkip"),
            mark_skip: skip("tickMarkSkip"),
            format: self.format(node)?,
            look: self.look(node)?,
            title: self
                .child(node, "title")
                .map(|t| self.title(t))
                .transpose()?,
            display_unit: unit,
        }))
    }

    /// `c:style`, or the one written for readers that do not know a newer
    /// style in its place.
    fn style(&self, root: NodeId) -> u32 {
        self.integer(root, "style")
            .or_else(|| {
                let choices = self.child(root, "AlternateContent")?;
                self.integer(self.child(choices, "Fallback")?, "style")
            })
            .unwrap_or(STYLE)
    }

    fn model(&self) -> Result<Model, ChartError> {
        let root = self.doc.root();
        let is_chart = self.name(root) == "chartSpace"
            && self
                .doc
                .name(root)
                .namespace
                .is_some_and(|n| CHART.contains(&n));
        let chart = self.child(root, "chart").filter(|_| is_chart);
        let Some(chart) = chart else {
            return Err(ChartError::NotAChart);
        };
        let area = self.child(chart, "plotArea").ok_or(ChartError::NotAChart)?;
        let mut model = Model {
            date1904: self.flag(root, "date1904", false),
            short_date: self.dates.map(|_| self.code(SYSTEM_DATE)),
            title_deleted: self.flag(chart, "autoTitleDeleted", false),
            title: self
                .child(chart, "title")
                .map(|t| self.title(t))
                .transpose()?,
            plot_manual: self.manual(area),
            blanks: match self.val(chart, "dispBlanksAs") {
                Some("gap") => Blanks::Gap,
                Some("span") => Blanks::Span,
                // `CT_DispBlanksAs`'s default (21.2.3.10).
                _ => Blanks::Zero,
            },
            space: self.format(root)?,
            plot: self.format(area)?,
            look: self.look(root)?,
            style: self.style(root),
            ..Model::default()
        };
        if let Some(floor) = self.child(chart, "floor") {
            model.floor = self.format(floor)?;
        }
        if let Some(wall) = self.child(chart, "backWall") {
            model.wall = self.format(wall)?;
        }
        if let Some(view) = self.child(chart, "view3D") {
            model.view = Some(View {
                rotate_x: self.number(view, "rotX").unwrap_or(0.0),
                rotate_y: self.number(view, "rotY").unwrap_or(0.0),
                right_angle: self.flag(view, "rAngAx", true),
                depth: self.number(view, "depthPercent").unwrap_or(100.0),
                height: self.number(view, "hPercent"),
                perspective: self.number(view, "perspective").unwrap_or(PERSPECTIVE),
            });
        }
        for node in self.children(area) {
            if let Some(group) = self.group(node)? {
                model.groups.push(group);
            } else if let Some(axis) = self.axis(node)? {
                model.axes.push(axis);
            }
        }
        if let Some(table) = self.child(area, "dTable") {
            model.data_table = Some(DataTable {
                horizontal: self.flag(table, "showHorzBorder", false),
                vertical: self.flag(table, "showVertBorder", false),
                outline: self.flag(table, "showOutline", false),
                keys: self.flag(table, "showKeys", false),
                look: self.look(table)?,
                format: self.format(table)?,
            });
        }
        if let Some(legend) = self.child(chart, "legend") {
            let hidden = self
                .all(legend, "legendEntry")
                .into_iter()
                .filter(|&e| self.flag(e, "delete", false))
                .filter_map(|e| self.integer(e, "idx"))
                .collect();
            model.legend = Some(Legend {
                place: match self.val(legend, "legendPos") {
                    Some("l") => LegendPlace::Left,
                    Some("t") => LegendPlace::Top,
                    Some("b") => LegendPlace::Bottom,
                    Some("tr") => LegendPlace::TopRight,
                    _ => LegendPlace::Right,
                },
                look: self.look(legend)?,
                format: self.format(legend)?,
                manual: self.manual(legend),
                overlay: self.flag(legend, "overlay", false),
                hidden,
            });
        }
        Ok(model)
    }
}

/// The chart a `chartSpace` part describes. Dates that follow the system are
/// shown as `dates` gives them, or as the file writes them.
pub fn read(
    doc: &XmlDoc,
    workbook: Option<&Workbook>,
    dates: Option<&ShortDate>,
) -> Result<Model, ChartError> {
    Reader {
        doc,
        workbook,
        dates,
        points: std::cell::Cell::new(MOST_CHART_POINTS),
    }
    .model()
}
