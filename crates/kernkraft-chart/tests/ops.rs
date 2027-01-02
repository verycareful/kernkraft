// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing a chart: the workbook and the caches together.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{chart, parse, workbook};
use kernkraft_chart::model::{Grouping, Model, Plot};
use kernkraft_chart::{
    edit, read, Cell, CellEdit, ChartError, ChartKind, ChartOp, ChartPart, Stacking, Workbook,
};
use kernkraft_opc::{Archive, Limits, XmlDoc};

const BARS: &str = "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>\
<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>\
<c:tx><c:strRef><c:f>Sheet1!$B$1</c:f></c:strRef></c:tx>\
<c:spPr/><c:invertIfNegative val=\"0\"/>\
<c:cat><c:strRef><c:f>Sheet1!$A$2:$A$3</c:f></c:strRef></c:cat>\
<c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f></c:numRef></c:val>\
</c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>\
<c:catAx><c:axId val=\"1\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:catAx>\
<c:valAx><c:axId val=\"2\"/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/></c:valAx>";

fn book() -> Workbook {
    workbook(&[["", "North"], ["Jan", "4"], ["Feb", "5"], ["Mar", "6"]])
}

/// The model as the part's caches alone give it.
fn cached(doc: &XmlDoc) -> Model {
    read(
        &parse(&String::from_utf8(doc.to_bytes()).unwrap()),
        None,
        None,
    )
    .unwrap()
}

fn apply(doc: &mut XmlDoc, book: &mut Workbook, op: ChartOp) -> bool {
    edit(doc, Some(book), &op).unwrap()
}

fn set(reference: &str, value: Cell) -> ChartOp {
    ChartOp::SetCells {
        cells: vec![CellEdit {
            reference: reference.to_owned(),
            value: Some(value),
        }],
    }
}

#[test]
fn cache_and_workbook_agree_after_an_edit() {
    let mut doc = parse(&chart(BARS, ""));
    let mut book = book();
    assert!(apply(&mut doc, &mut book, set("B3", Cell::Number(9.5))));
    apply(
        &mut doc,
        &mut book,
        set("Sheet1!A2", Cell::Text("A & <B>".to_owned())),
    );
    apply(
        &mut doc,
        &mut book,
        set("B1", Cell::Text("South".to_owned())),
    );

    let series = &cached(&doc).groups[0].series[0];
    assert_eq!(series.values, vec![Some(4.0), Some(9.5)]);
    assert_eq!(series.categories[0].as_deref(), Some("A & <B>"));
    assert_eq!(series.name.as_deref(), Some("South"));
    let again = Workbook::from_bytes(book.to_bytes().unwrap(), &Limits::default()).unwrap();
    assert_eq!(
        again.range("Sheet1!$B$3").unwrap(),
        vec![Some(Cell::Number(9.5))]
    );
    assert_eq!(
        again.range("Sheet1!$A$2").unwrap(),
        vec![Some(Cell::Text("A & <B>".to_owned()))]
    );
}

#[test]
fn a_cell_outside_the_sheet_is_refused() {
    let mut doc = parse(&chart(BARS, ""));
    for reference in ["Sheet9!A1", "nothing", "XFE1"] {
        let done = edit(
            &mut doc,
            Some(&mut book()),
            &set(reference, Cell::Number(1.0)),
        );
        assert!(matches!(done, Err(ChartError::NoCell(_))), "{reference}");
    }
}

#[test]
fn formulas_in_the_workbook_are_kept_and_marked_for_recalculation() {
    let sheet = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let relationships = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut archive = Archive::empty(&Limits::default());
    let mut set_part = |name: &str, xml: String| archive.set(name, xml.into_bytes());
    set_part(
        "xl/workbook.xml",
        format!(
            "<workbook xmlns=\"{sheet}\" xmlns:r=\"{relationships}\"><sheets>\
             <sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
        ),
    );
    set_part(
        "xl/_rels/workbook.xml.rels",
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>"
            .to_owned(),
    );
    set_part(
        "xl/worksheets/sheet1.xml",
        format!(
            "<worksheet xmlns=\"{sheet}\"><sheetData><row r=\"1\"><c r=\"A1\"><v>2</v></c>\
             <c r=\"C1\" s=\"3\"><f>A1*2</f><v>4</v></c></row></sheetData></worksheet>"
        ),
    );
    let mut book =
        Workbook::from_bytes(archive.to_bytes(None).unwrap(), &Limits::default()).unwrap();
    book.write(&[
        ("A1".to_owned(), Some(Cell::Number(7.0))),
        ("B1".to_owned(), Some(Cell::Number(1.0))),
        ("A3".to_owned(), Some(Cell::Number(3.0))),
    ])
    .unwrap();

    let saved = Archive::from_bytes(book.to_bytes().unwrap(), &Limits::default()).unwrap();
    let part = |name: &str| String::from_utf8(saved.read(name).unwrap().into_owned()).unwrap();
    let cells = part("xl/worksheets/sheet1.xml");
    assert!(cells.contains("<f>A1*2</f>"), "{cells}");
    let (a, b, c, third) = (
        cells.find("r=\"A1\""),
        cells.find("r=\"B1\""),
        cells.find("r=\"C1\""),
        cells.find("<row r=\"3\""),
    );
    assert!(a < b && b < c && c < third, "{cells}");
    assert!(part("xl/workbook.xml").contains("fullCalcOnLoad=\"1\""));
}

#[test]
fn changing_kind_keeps_the_data() {
    let mut doc = parse(&chart(BARS, ""));
    let mut book = book();
    apply(&mut doc, &mut book, set("B2", Cell::Number(4.0)));
    let before = cached(&doc).groups[0].series[0].clone();
    for (kind, plot) in [
        (ChartKind::Line, Plot::Line),
        (ChartKind::Pie, Plot::Pie),
        (ChartKind::Scatter, Plot::Scatter),
        (ChartKind::Area, Plot::Area),
        (ChartKind::Doughnut, Plot::Doughnut),
        (ChartKind::Radar, Plot::Radar),
        (ChartKind::Bar, Plot::Bar),
    ] {
        apply(
            &mut doc,
            &mut book,
            ChartOp::SetKind {
                kind,
                stacking: Stacking::Stacked,
            },
        );
        let model = cached(&doc);
        assert_eq!(model.groups.len(), 1);
        assert_eq!(model.groups[0].plot, plot);
        let series = &model.groups[0].series[0];
        assert_eq!(series.values, before.values, "{kind:?}");
        assert_eq!(series.name, before.name);
        let axes = if matches!(kind, ChartKind::Pie | ChartKind::Doughnut) {
            0
        } else {
            2
        };
        assert_eq!(model.axes.len(), axes, "{kind:?}");
    }
    let model = cached(&doc);
    assert!(model.groups[0].horizontal);
    assert_eq!(model.groups[0].grouping, Grouping::Stacked);
}

#[test]
fn a_range_and_a_switch_make_the_series_anew() {
    let mut doc = parse(&chart(BARS, ""));
    let mut book = book();
    apply(
        &mut doc,
        &mut book,
        ChartOp::SetRange {
            range: "Sheet1!A1:B4".to_owned(),
        },
    );
    let series = cached(&doc).groups[0].series.clone();
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].values, vec![Some(4.0), Some(5.0), Some(6.0)]);

    apply(&mut doc, &mut book, ChartOp::SwitchRowsColumns);
    let series = cached(&doc).groups[0].series.clone();
    let names: Vec<_> = series.iter().map(|s| s.name.clone().unwrap()).collect();
    assert_eq!(names, ["Jan", "Feb", "Mar"]);
    assert_eq!(series[2].values, vec![Some(6.0)]);
    assert_eq!(series[0].categories, vec![Some("North".to_owned())]);
    assert_eq!(series[1].index, 1);

    apply(&mut doc, &mut book, ChartOp::SwitchRowsColumns);
    let series = cached(&doc).groups[0].series.clone();
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].values, vec![Some(4.0), Some(5.0), Some(6.0)]);
}

#[test]
fn parts_and_style_are_added_and_taken_away() {
    let mut doc = parse(&chart(BARS, ""));
    let mut book = book();
    let mut part = |doc: &mut XmlDoc, part: ChartPart| {
        apply(doc, &mut book, ChartOp::SetPart(part));
    };
    part(
        &mut doc,
        ChartPart::Title {
            text: Some("Sales".to_owned()),
        },
    );
    part(
        &mut doc,
        ChartPart::Legend {
            at: Some(kernkraft_chart::LegendAt::Bottom),
        },
    );
    part(&mut doc, ChartPart::DataLabels { shown: true });
    part(&mut doc, ChartPart::Gridlines { shown: true });
    let model = cached(&doc);
    assert_eq!(model.title.as_ref().unwrap().paragraphs[0][0].0, "Sales");
    assert!(model.legend.is_some());
    assert!(model.groups[0].labels.as_ref().unwrap().value);
    assert!(model.axes[1].major_gridlines.is_some());

    part(&mut doc, ChartPart::Title { text: None });
    part(&mut doc, ChartPart::Legend { at: None });
    part(&mut doc, ChartPart::Gridlines { shown: false });
    let model = cached(&doc);
    assert!(model.title.is_none() && model.title_deleted);
    assert!(model.legend.is_none());
    assert!(model.axes[1].major_gridlines.is_none());

    edit(&mut doc, None, &ChartOp::SetStyle { style: 10 }).unwrap();
    assert!(String::from_utf8(doc.to_bytes())
        .unwrap()
        .contains("<c:style val=\"10\"/><c:chart>"));
}

#[test]
fn an_app_can_send_each_change() {
    for sent in [
        r#"{"type":"setCells","cells":[{"reference":"B2","value":3},{"reference":"A2","value":"x"},{"reference":"C2","value":null}]}"#,
        r#"{"type":"setRange","range":"Sheet1!A1:D5"}"#,
        r#"{"type":"switchRowsColumns"}"#,
        r#"{"type":"setKind","kind":"line","stacking":"percent"}"#,
        r#"{"type":"setKind","kind":"pie"}"#,
        r#"{"type":"setStyle","style":3}"#,
        r#"{"type":"setPart","part":"title","text":"Sales"}"#,
        r#"{"type":"setPart","part":"legend","at":null}"#,
        r#"{"type":"setPart","part":"axisTitle","axis":"value","text":"kg"}"#,
    ] {
        let op: Result<ChartOp, _> = serde_json::from_str(sent);
        assert!(op.is_ok(), "{sent}: {op:?}");
    }
}

/// A range no sheet answers would leave every cache empty.
#[test]
fn a_range_that_cannot_be_read_changes_nothing() {
    for range in ["Nope!A1:B2", "Sheet1!A1:B200000"] {
        let mut doc = parse(&chart(BARS, ""));
        let mut book = book();
        let before = doc.to_bytes();
        let op = ChartOp::SetRange {
            range: range.to_owned(),
        };
        let result = edit(&mut doc, Some(&mut book), &op);
        assert!(matches!(result, Err(ChartError::NoCell(_))), "{range}");
        assert_eq!(doc.to_bytes(), before);
    }
}

#[test]
fn a_new_grouping_and_title_keep_what_the_chart_said_of_them() {
    let series = "<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:shape val=\"box\"/></c:ser>";
    let plot = format!(
        "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{series}\
         <c:dLbls><c:showVal val=\"1\"/></c:dLbls><c:gapWidth val=\"30\"/>\
         <c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>"
    );
    let mut doc = parse(&chart(&plot, ""));
    let mut book = book();
    let kind = ChartKind::Column;
    apply(
        &mut doc,
        &mut book,
        ChartOp::SetKind {
            kind,
            stacking: Stacking::Stacked,
        },
    );
    let title =
        "<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:rPr b=\"1\"/><a:t>Old</a:t></a:r></a:p>\
                 </c:rich></c:tx><c:overlay val=\"1\"/></c:title>";
    let mut titled = parse(&chart("", title));
    let text = Some("New".to_owned());
    apply(
        &mut titled,
        &mut book,
        ChartOp::SetPart(ChartPart::Title { text }),
    );
    let written = String::from_utf8(doc.to_bytes()).unwrap();
    for kept in [
        "<c:dLbls>",
        "<c:gapWidth val=\"30\"/>",
        "<c:shape val=\"box\"/>",
        "<c:grouping val=\"stacked\"/>",
    ] {
        assert!(written.contains(kept), "{kept}: {written}");
    }
    let written = String::from_utf8(titled.to_bytes()).unwrap();
    for kept in [
        "<a:rPr b=\"1\"/>",
        "<a:t>New</a:t>",
        "<c:overlay val=\"1\"/>",
    ] {
        assert!(written.contains(kept), "{kept}: {written}");
    }
}
