// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A new chart of each kind with sample data: its part and the workbook the
//! part's caches come from (ECMA-376 Part 1, 21.2 and 18; MS-ODRAWXML for
//! the newer kinds). Map charts are not made: their regions need online data.

use std::sync::Arc;

use kernkraft_opc::{Archive, Limits, XmlDoc};
use serde::{Deserialize, Serialize};

use crate::ops::{edit, escaped, fill_caches, ChartKind, ChartOp, Stacking};
use crate::workbook::{column_name, Workbook};
use crate::ChartError;

const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const STRICT_DRAWING: &str = "http://purl.oclc.org/ooxml/drawingml/main";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const STRICT_CHART: &str = "http://purl.oclc.org/ooxml/drawingml/chart";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STRICT_RELATIONSHIPS: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const NEWER: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
const SHEET: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
const SHEET_NAME: &str = "Sheet1";

/// The kinds a new chart can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NewKind {
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
    Scatter,
    Radar,
    Bubble,
    Stock,
    Surface,
    Waterfall,
    Treemap,
    Sunburst,
    Histogram,
    Pareto,
    BoxWhisker,
    Funnel,
}

pub const ALL_KINDS: [NewKind; 18] = [
    NewKind::Column,
    NewKind::Bar,
    NewKind::Line,
    NewKind::Area,
    NewKind::Pie,
    NewKind::Doughnut,
    NewKind::Scatter,
    NewKind::Radar,
    NewKind::Bubble,
    NewKind::Stock,
    NewKind::Surface,
    NewKind::Waterfall,
    NewKind::Treemap,
    NewKind::Sunburst,
    NewKind::Histogram,
    NewKind::Pareto,
    NewKind::BoxWhisker,
    NewKind::Funnel,
];

/// The parts of a chart to be put in a document.
#[derive(Debug, Clone)]
pub struct NewChart {
    pub part: Vec<u8>,
    pub workbook: Vec<u8>,
    /// For a newer kind, the prefix and namespace a reader must know to draw
    /// it; the part is then a `cx:chartSpace`.
    pub requires: Option<(&'static str, &'static str)>,
}

/// Sample data: the header row, then the rows, numbers as written.
type Table = &'static [&'static [&'static str]];

const SERIES: Table = &[
    &["", "Series 1", "Series 2", "Series 3"],
    &["Category 1", "5", "3", "2"],
    &["Category 2", "3", "4", "3"],
    &["Category 3", "4", "2", "4"],
    &["Category 4", "6", "3", "5"],
];
const ONE_SERIES: Table = &[
    &["", "Series 1"],
    &["Category 1", "8"],
    &["Category 2", "4"],
    &["Category 3", "3"],
    &["Category 4", "2"],
];
const POINTS: Table = &[
    &["X", "Series 1", "Size"],
    &["1", "3", "4"],
    &["2", "5", "7"],
    &["3", "4", "3"],
    &["4", "7", "6"],
];
const PRICES: Table = &[
    &["", "High", "Low", "Close"],
    &["Day 1", "32", "24", "28"],
    &["Day 2", "35", "27", "31"],
    &["Day 3", "34", "28", "29"],
    &["Day 4", "38", "29", "36"],
];
const STEPS: Table = &[
    &["", "Series 1"],
    &["Start", "100"],
    &["Sales", "40"],
    &["Costs", "-30"],
    &["Tax", "-15"],
    &["End", "95"],
];
const STAGES: Table = &[
    &["", "Series 1"],
    &["Visits", "500"],
    &["Signed up", "300"],
    &["Tried", "200"],
    &["Bought", "80"],
];
const VALUES: Table = &[
    &["Series 1"],
    &["2"],
    &["4"],
    &["5"],
    &["5"],
    &["6"],
    &["7"],
    &["7"],
    &["8"],
    &["8"],
    &["9"],
    &["10"],
    &["11"],
    &["12"],
    &["14"],
    &["17"],
    &["21"],
];
const CAUSES: Table = &[
    &["", "Series 1"],
    &["Late", "4"],
    &["Damaged", "12"],
    &["Wrong item", "7"],
    &["Late", "6"],
    &["Damaged", "5"],
    &["Other", "2"],
];
const SPREADS: Table = &[
    &["", "Series 1", "Series 2"],
    &["Category 1", "3", "5"],
    &["Category 1", "7", "9"],
    &["Category 1", "8", "11"],
    &["Category 1", "12", "12"],
    &["Category 1", "26", "14"],
    &["Category 2", "4", "2"],
    &["Category 2", "6", "7"],
    &["Category 2", "9", "8"],
    &["Category 2", "11", "10"],
    &["Category 2", "13", "19"],
];
const TREE: Table = &[
    &["Branch", "Stem", "Leaf", "Series 1"],
    &["Branch 1", "Stem 1", "Leaf 1", "22"],
    &["Branch 1", "Stem 1", "Leaf 2", "12"],
    &["Branch 1", "Stem 2", "Leaf 3", "18"],
    &["Branch 2", "Stem 3", "Leaf 4", "87"],
    &["Branch 2", "Stem 3", "Leaf 5", "88"],
    &["Branch 3", "Stem 4", "Leaf 6", "17"],
    &["Branch 3", "Stem 4", "Leaf 7", "9"],
    &["Branch 3", "Stem 5", "Leaf 8", "25"],
];

fn table_of(kind: NewKind) -> Table {
    match kind {
        NewKind::Pie | NewKind::Doughnut => ONE_SERIES,
        NewKind::Scatter | NewKind::Bubble => POINTS,
        NewKind::Stock => PRICES,
        NewKind::Waterfall => STEPS,
        NewKind::Funnel => STAGES,
        NewKind::Histogram => VALUES,
        NewKind::Pareto => CAUSES,
        NewKind::BoxWhisker => SPREADS,
        NewKind::Treemap | NewKind::Sunburst => TREE,
        _ => SERIES,
    }
}

fn workbook_of(table: Table) -> Result<Vec<u8>, ChartError> {
    let limits = Limits::default();
    let mut archive = Archive::empty(&limits);
    let mut set = |name: &str, xml: String| archive.set(name, xml.into_bytes());
    set(
        "[Content_Types].xml",
        format!(
            "<Types xmlns=\"{PACKAGE}/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
             <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
             </Types>"
        ),
    );
    set(
        "_rels/.rels",
        format!(
            "<Relationships xmlns=\"{PACKAGE}/relationships\"><Relationship Id=\"rId1\" \
             Type=\"{RELATIONSHIPS}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
        ),
    );
    set(
        "xl/workbook.xml",
        format!(
            "<workbook xmlns=\"{SHEET}\" xmlns:r=\"{RELATIONSHIPS}\"><sheets>\
             <sheet name=\"{SHEET_NAME}\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
        ),
    );
    set(
        "xl/_rels/workbook.xml.rels",
        format!(
            "<Relationships xmlns=\"{PACKAGE}/relationships\"><Relationship Id=\"rId1\" \
             Type=\"{RELATIONSHIPS}/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>"
        ),
    );
    let rows: String = table
        .iter()
        .zip(1u32..)
        .map(|(row, number)| {
            let cells: String = row
                .iter()
                .zip(0u32..)
                .filter(|(value, _)| !value.is_empty())
                .map(|(value, column)| {
                    let at = format!("{}{number}", column_name(column));
                    if number > 1 && value.parse::<f64>().is_ok() {
                        format!("<c r=\"{at}\"><v>{value}</v></c>")
                    } else {
                        format!(
                            "<c r=\"{at}\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                            escaped(value)
                        )
                    }
                })
                .collect();
            format!("<row r=\"{number}\">{cells}</row>")
        })
        .collect();
    set(
        "xl/worksheets/sheet1.xml",
        format!("<worksheet xmlns=\"{SHEET}\"><sheetData>{rows}</sheetData></worksheet>"),
    );
    Ok(archive.to_bytes(Some("[Content_Types].xml"))?)
}

/// `$B$2:$B$5` of the sheet: column `x`, from row `first` to `last` from 1.
fn cells(x: usize, first: usize, last: usize) -> String {
    // A sample table has a handful of columns.
    let column = column_name(x as u32);
    if first == last {
        format!("{SHEET_NAME}!${column}${first}")
    } else {
        format!("{SHEET_NAME}!${column}${first}:${column}${last}")
    }
}

fn reference(tag: &str, kind: &str, formula: &str) -> String {
    format!("<c:{tag}><c:{kind}><c:f>{formula}</c:f></c:{kind}></c:{tag}>")
}

/// A `c:ser` named by the header of column `x`.
fn series(number: usize, x: usize, between: &str, data: &str) -> String {
    let name = reference("tx", "strRef", &cells(x, 1, 1));
    format!(
        "<c:ser><c:idx val=\"{number}\"/><c:order val=\"{number}\"/>{name}{between}{data}</c:ser>"
    )
}

fn axis(tag: &str, id: u32, cross: u32, side: &str, tail: &str) -> String {
    format!(
        "<c:{tag}><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling>\
         <c:delete val=\"0\"/><c:axPos val=\"{side}\"/>{}\
         <c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/>\
         <c:crossAx val=\"{cross}\"/><c:crosses val=\"autoZero\"/>{tail}</c:{tag}>",
        if tag == "valAx" && side == "l" {
            "<c:majorGridlines/>"
        } else {
            ""
        }
    )
}

const CATEGORY_TAIL: &str =
    "<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/>";
const VALUE_TAIL: &str = "<c:crossBetween val=\"between\"/>";

/// The plot area of a chart of one of the older kinds. Those that `SetKind`
/// can reach start as clustered columns.
fn plot(kind: NewKind, table: Table) -> String {
    let rows = table.len();
    let columns = table[0].len();
    let values = |x: usize| reference("val", "numRef", &cells(x, 2, rows));
    let categories = |kind: &str| reference("cat", kind, &cells(0, 2, rows));
    let points = |x: usize| {
        format!(
            "{}{}",
            reference("xVal", "numRef", &cells(0, 2, rows)),
            reference("yVal", "numRef", &cells(x, 2, rows))
        )
    };
    let ids = "<c:axId val=\"500000001\"/><c:axId val=\"500000002\"/>";
    let axes = |first: &str, tail: &str| {
        format!(
            "{}{}",
            axis(first, 500_000_001, 500_000_002, "b", tail),
            axis("valAx", 500_000_002, 500_000_001, "l", VALUE_TAIL)
        )
    };
    match kind {
        NewKind::Bubble => {
            let data = format!(
                "{}{}<c:bubble3D val=\"0\"/>",
                points(1),
                reference("bubbleSize", "numRef", &cells(2, 2, rows))
            );
            let one = series(0, 1, "<c:invertIfNegative val=\"0\"/>", &data);
            format!(
                "<c:bubbleChart><c:varyColors val=\"0\"/>{one}<c:bubbleScale val=\"100\"/>\
                 <c:showNegBubbles val=\"0\"/>{ids}</c:bubbleChart>{}",
                axes("valAx", VALUE_TAIL)
            )
        }
        NewKind::Stock => {
            let all: String = (1..columns)
                .map(|x| {
                    // The close is marked; high and low end the line.
                    let symbol = if x + 1 == columns { "dash" } else { "none" };
                    let marker = format!("<c:spPr><a:ln><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"{symbol}\"/></c:marker>");
                    let data = format!("{}{}<c:smooth val=\"0\"/>", categories("strRef"), values(x));
                    series(x - 1, x, &marker, &data)
                })
                .collect();
            format!(
                "<c:stockChart>{all}<c:hiLowLines/>{ids}</c:stockChart>{}",
                axes("catAx", CATEGORY_TAIL)
            )
        }
        NewKind::Surface => {
            let all: String = (1..columns)
                .map(|x| {
                    series(
                        x - 1,
                        x,
                        "",
                        &format!("{}{}", categories("strRef"), values(x)),
                    )
                })
                .collect();
            let third = axis("serAx", 500_000_003, 500_000_002, "b", "");
            format!(
                "<c:surfaceChart><c:wireframe val=\"0\"/>{all}{ids}<c:axId val=\"500000003\"/></c:surfaceChart>{}{third}",
                axes("catAx", CATEGORY_TAIL)
            )
        }
        _ => {
            let numbers = kind == NewKind::Scatter;
            // The third column of the points table is a bubble's size.
            let last = if numbers { 2 } else { columns };
            let cat_kind = if numbers { "numRef" } else { "strRef" };
            // PowerPoint's scatter chart starts with points alone.
            let between = if numbers {
                "<c:spPr><a:ln><a:noFill/></a:ln></c:spPr>"
            } else {
                "<c:invertIfNegative val=\"0\"/>"
            };
            let all: String = (1..last)
                .map(|x| {
                    let data = format!("{}{}", categories(cat_kind), values(x));
                    series(x - 1, x, between, &data)
                })
                .collect();
            format!(
                "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>\
                 {all}<c:gapWidth val=\"150\"/>{ids}</c:barChart>{}",
                axes("catAx", CATEGORY_TAIL)
            )
        }
    }
}

fn older(
    kind: NewKind,
    stacking: Stacking,
    table: Table,
    strict: bool,
) -> Result<String, ChartError> {
    let (chart, drawing, relationships) = if strict {
        (STRICT_CHART, STRICT_DRAWING, STRICT_RELATIONSHIPS)
    } else {
        (CHART, DRAWING, RELATIONSHIPS)
    };
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <c:chartSpace xmlns:c=\"{chart}\" xmlns:a=\"{drawing}\" xmlns:r=\"{relationships}\">\
         <c:roundedCorners val=\"0\"/><c:chart><c:autoTitleDeleted val=\"0\"/>\
         <c:plotArea><c:layout/>{}</c:plotArea>\
         <c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend>\
         <c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>\
         <c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData></c:chartSpace>",
        plot(kind, table)
    );
    let to = match kind {
        NewKind::Column => Some(ChartKind::Column),
        NewKind::Bar => Some(ChartKind::Bar),
        NewKind::Line => Some(ChartKind::Line),
        NewKind::Area => Some(ChartKind::Area),
        NewKind::Pie => Some(ChartKind::Pie),
        NewKind::Doughnut => Some(ChartKind::Doughnut),
        NewKind::Scatter => Some(ChartKind::Scatter),
        NewKind::Radar => Some(ChartKind::Radar),
        _ => None,
    };
    let limits = Limits::default();
    let mut doc = XmlDoc::parse(Arc::from(xml.into_bytes()), &limits)?;
    if let Some(kind) = to {
        edit(&mut doc, None, &ChartOp::SetKind { kind, stacking })?;
    }
    String::from_utf8(doc.to_bytes()).map_err(|_| ChartError::NotAChart)
}

fn levels(table: Table, columns: std::ops::Range<usize>) -> String {
    // The level nearest a point is the last of the category columns.
    columns
        .rev()
        .map(|x| {
            let points: String = table
                .iter()
                .skip(1)
                .enumerate()
                .map(|(i, row)| format!("<cx:pt idx=\"{i}\">{}</cx:pt>", escaped(row[x])))
                .collect();
            format!("<cx:lvl ptCount=\"{}\">{points}</cx:lvl>", table.len() - 1)
        })
        .collect()
}

fn newer(kind: NewKind, table: Table, strict: bool) -> String {
    let (drawing, relationships) = if strict {
        (STRICT_DRAWING, STRICT_RELATIONSHIPS)
    } else {
        (DRAWING, RELATIONSHIPS)
    };
    let rows = table.len();
    let columns = table[0].len();
    let layout = match kind {
        NewKind::Waterfall => "waterfall",
        NewKind::Treemap => "treemap",
        NewKind::Sunburst => "sunburst",
        NewKind::BoxWhisker => "boxWhisker",
        NewKind::Funnel => "funnel",
        _ => "clusteredColumn",
    };
    // The category columns, then the value columns.
    let (categories, values) = match kind {
        NewKind::Histogram => (0..0, 0..1),
        NewKind::Treemap | NewKind::Sunburst => (0..columns - 1, columns - 1..columns),
        _ => (0..1, 1..columns),
    };
    let span = |x: &std::ops::Range<usize>| {
        format!(
            "{SHEET_NAME}!${}$2:${}${rows}",
            column_name(x.start as u32),
            column_name((x.end - 1) as u32)
        )
    };
    let dimension = if matches!(kind, NewKind::Treemap | NewKind::Sunburst) {
        "size"
    } else {
        "val"
    };
    let mut data = String::new();
    let mut all = String::new();
    for (number, x) in values.enumerate() {
        let strings = if categories.is_empty() {
            String::new()
        } else {
            format!(
                "<cx:strDim type=\"cat\"><cx:f>{}</cx:f>{}</cx:strDim>",
                span(&categories),
                levels(table, categories.clone())
            )
        };
        let points: String = table
            .iter()
            .skip(1)
            .enumerate()
            .map(|(i, row)| format!("<cx:pt idx=\"{i}\">{}</cx:pt>", row[x]))
            .collect();
        data.push_str(&format!(
            "<cx:data id=\"{number}\">{strings}<cx:numDim type=\"{dimension}\"><cx:f>{}</cx:f>\
             <cx:lvl ptCount=\"{}\" formatCode=\"General\">{points}</cx:lvl></cx:numDim></cx:data>",
            cells(x, 2, rows),
            rows - 1
        ));
        let settings = match kind {
            NewKind::Waterfall => format!(
                "<cx:layoutPr><cx:subtotals><cx:idx val=\"0\"/><cx:idx val=\"{}\"/></cx:subtotals></cx:layoutPr>",
                rows - 2
            ),
            NewKind::Histogram => "<cx:layoutPr><cx:binning intervalClosed=\"r\"/></cx:layoutPr>".to_owned(),
            NewKind::Pareto => "<cx:layoutPr><cx:aggregation/></cx:layoutPr><cx:axisId val=\"1\"/>".to_owned(),
            NewKind::BoxWhisker => "<cx:layoutPr><cx:visibility meanLine=\"0\" meanMarker=\"1\" nonoutliers=\"0\" outliers=\"1\"/>\
                                    <cx:statistics quartileMethod=\"exclusive\"/></cx:layoutPr>"
                .to_owned(),
            NewKind::Treemap => "<cx:layoutPr><cx:parentLabelLayout val=\"overlapping\"/></cx:layoutPr>".to_owned(),
            _ => String::new(),
        };
        let labels = match kind {
            NewKind::Waterfall => "<cx:dataLabels pos=\"outEnd\"><cx:visibility seriesName=\"0\" categoryName=\"0\" value=\"1\"/></cx:dataLabels>",
            NewKind::Funnel => "<cx:dataLabels><cx:visibility seriesName=\"0\" categoryName=\"0\" value=\"1\"/></cx:dataLabels>",
            NewKind::Treemap | NewKind::Sunburst => "<cx:dataLabels><cx:visibility seriesName=\"0\" categoryName=\"1\" value=\"0\"/></cx:dataLabels>",
            _ => "",
        };
        all.push_str(&format!(
            "<cx:series layoutId=\"{layout}\" uniqueId=\"{{00000000-0000-4000-8000-{number:012}}}\">\
             <cx:tx><cx:txData><cx:f>{}</cx:f><cx:v>{}</cx:v></cx:txData></cx:tx>\
             {labels}<cx:dataId val=\"{number}\"/>{settings}</cx:series>",
            cells(x, 1, 1),
            escaped(table[0][x])
        ));
    }
    if kind == NewKind::Pareto {
        all.push_str(
            "<cx:series layoutId=\"paretoLine\" ownerIdx=\"0\" uniqueId=\"{00000000-0000-4000-8000-000000000001}\">\
             <cx:axisId val=\"2\"/></cx:series>",
        );
    }
    let gap = match kind {
        NewKind::Histogram | NewKind::Pareto => Some("0"),
        NewKind::Waterfall => Some("0.5"),
        NewKind::BoxWhisker => Some("1"),
        NewKind::Funnel => Some("0.06"),
        _ => None,
    };
    let mut axes = String::new();
    if let Some(gap) = gap {
        axes = format!(
            "<cx:axis id=\"0\"><cx:catScaling gapWidth=\"{gap}\"/><cx:tickLabels/></cx:axis>"
        );
        if kind != NewKind::Funnel {
            axes.push_str(
                "<cx:axis id=\"1\"><cx:valScaling/><cx:majorGridlines/><cx:tickLabels/></cx:axis>",
            );
        }
        if kind == NewKind::Pareto {
            axes.push_str(
                "<cx:axis id=\"2\"><cx:valScaling max=\"1\" min=\"0\"/><cx:units unit=\"percentage\"/><cx:tickLabels/></cx:axis>",
            );
        }
    }
    let legend = if matches!(kind, NewKind::Waterfall | NewKind::Treemap) {
        "<cx:legend pos=\"t\" align=\"ctr\" overlay=\"0\"/>"
    } else {
        ""
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <cx:chartSpace xmlns:a=\"{drawing}\" xmlns:r=\"{relationships}\" xmlns:cx=\"{NEWER}\">\
         <cx:chartData><cx:externalData r:id=\"rId1\" cx:autoUpdate=\"0\"/>{data}</cx:chartData>\
         <cx:chart><cx:title pos=\"t\" align=\"ctr\" overlay=\"0\"/>\
         <cx:plotArea><cx:plotAreaRegion>{all}</cx:plotAreaRegion>{axes}</cx:plotArea>{legend}</cx:chart></cx:chartSpace>"
    )
}

/// A chart of `kind` with sample data, for a transitional or strict document.
pub fn new_chart(kind: NewKind, stacking: Stacking, strict: bool) -> Result<NewChart, ChartError> {
    let table = table_of(kind);
    let workbook = workbook_of(table)?;
    let requires = match kind {
        NewKind::Waterfall
        | NewKind::Treemap
        | NewKind::Sunburst
        | NewKind::Histogram
        | NewKind::Pareto
        | NewKind::BoxWhisker => Some((
            "cx1",
            "http://schemas.microsoft.com/office/drawing/2015/9/8/chartex",
        )),
        NewKind::Funnel => Some((
            "cx2",
            "http://schemas.microsoft.com/office/drawing/2015/10/21/chartex",
        )),
        _ => None,
    };
    let part = if requires.is_some() {
        newer(kind, table, strict).into_bytes()
    } else {
        let xml = older(kind, stacking, table, strict)?;
        let limits = Limits::default();
        let mut doc = XmlDoc::parse(Arc::from(xml.into_bytes()), &limits)?;
        // The caches, from the workbook's cells.
        fill_caches(&mut doc, &Workbook::from_bytes(workbook.clone(), &limits)?)?;
        doc.to_bytes()
    };
    Ok(NewChart {
        part,
        workbook,
        requires,
    })
}
