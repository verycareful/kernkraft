// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing a chart on a slide: its workbook, its part, and undo.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use common::{Builder, Slide};
use kernkraft_fs::NoProgress;
use kernkraft_opc::{Archive, Limits};
use kernkraft_pptx::{
    Cell, CellEdit, ChartKind, ChartOp, Deck, EditSession, ObjectOp, Op, OpenOptions, Saved,
    SlideId, Stacking, ALL_KINDS,
};
use kernkraft_scene::Step;

const SHEET: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// The id of the first slide in a built deck.
const FIRST: SlideId = SlideId(256);

fn workbook() -> Vec<u8> {
    let mut archive = Archive::empty(&Limits::default());
    let mut set = |name: &str, xml: String| archive.set(name, xml.into_bytes());
    set(
        "xl/workbook.xml",
        format!(
            "<workbook xmlns=\"{SHEET}\" xmlns:r=\"{RELATIONSHIPS}\"><sheets>\
             <sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
        ),
    );
    set(
        "xl/_rels/workbook.xml.rels",
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>"
            .to_owned(),
    );
    set(
        "xl/worksheets/sheet1.xml",
        format!(
            "<worksheet xmlns=\"{SHEET}\"><sheetData>\
             <row r=\"1\"><c r=\"B1\" t=\"inlineStr\"><is><t>North</t></is></c></row>\
             <row r=\"2\"><c r=\"A2\" t=\"inlineStr\"><is><t>Jan</t></is></c><c r=\"B2\"><v>4</v></c></row>\
             </sheetData></worksheet>"
        ),
    );
    archive.to_bytes(None).unwrap()
}

fn chart() -> String {
    "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" \
     xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
     <c:chart><c:plotArea><c:barChart><c:barDir val=\"col\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>\
     <c:cat><c:strRef><c:f>Sheet1!$A$2</c:f></c:strRef></c:cat>\
     <c:val><c:numRef><c:f>Sheet1!$B$2</c:f><c:numCache><c:formatCode>General</c:formatCode>\
     <c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>4</c:v></c:pt></c:numCache></c:numRef></c:val>\
     </c:ser></c:barChart></c:plotArea></c:chart>\
     <c:externalData r:id=\"rId1\"/></c:chartSpace>"
        .to_owned()
}

fn builder() -> Builder {
    let mut slide = Slide::with(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"2\" name=\"Chart\"/><p:cNvGraphicFramePr/>\
         <p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"5080000\" cy=\"3810000\"/></p:xfrm>\
         <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\">\
         <c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"rId9\"/>\
         </a:graphicData></a:graphic></p:graphicFrame>",
    );
    slide.rels.push((
        "rId9".to_owned(),
        "chart".to_owned(),
        "../charts/chart1.xml".to_owned(),
    ));
    let mut builder = Builder::new(vec![slide]);
    let relationships = format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"{RELATIONSHIPS}/package\" Target=\"../embeddings/Microsoft_Excel_Worksheet1.xlsx\"/></Relationships>"
    );
    builder.parts = vec![
        ("ppt/charts/chart1.xml".to_owned(), chart().into_bytes()),
        (
            "ppt/charts/_rels/chart1.xml.rels".to_owned(),
            relationships.into_bytes(),
        ),
        (
            "ppt/embeddings/Microsoft_Excel_Worksheet1.xlsx".to_owned(),
            workbook(),
        ),
    ];
    builder
}

fn parts(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    (0..zip.len())
        .map(|at| {
            let mut entry = zip.by_index(at).unwrap();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            (entry.name().unwrap().into_owned(), data)
        })
        .collect()
}

fn open(path: &Path) -> EditSession {
    EditSession::new(Deck::open(path, &OpenOptions::default(), &NoProgress).unwrap())
}

fn chart_op(op: ChartOp) -> Op {
    Op::Chart {
        slide: FIRST,
        shape: 2,
        op,
    }
}

fn save(edit: &mut EditSession) {
    assert_eq!(edit.save(&[]).unwrap(), Saved::Written);
}

#[test]
fn a_data_edit_writes_the_workbook_and_undo_gives_the_first_parts_back() {
    let path = builder().file();
    let before = parts(&path);
    let mut edit = open(&path);
    let data = edit.chart_data(FIRST, 2).unwrap();
    assert_eq!(data.sheet, "Sheet1");
    assert_eq!(data.cells[1][1], Some(Cell::Number(4.0)));

    let changed = edit
        .apply(chart_op(ChartOp::SetCells {
            cells: vec![CellEdit {
                reference: "B2".to_owned(),
                value: Some(Cell::Number(40.0)),
            }],
        }))
        .unwrap();
    assert!(!changed.layers.is_empty());
    assert_eq!(
        edit.chart_data(FIRST, 2).unwrap().cells[1][1],
        Some(Cell::Number(40.0))
    );
    edit.apply(chart_op(ChartOp::SetKind {
        kind: ChartKind::Line,
        stacking: Stacking::None,
    }))
    .unwrap();
    save(&mut edit);
    let after = parts(&path);
    let text = String::from_utf8(after["ppt/charts/chart1.xml"].clone()).unwrap();
    assert!(text.contains("<c:v>40</c:v>") && text.contains("lineChart"));
    let books: Vec<_> = after.keys().filter(|k| k.ends_with(".xlsx")).collect();
    assert_eq!(books.len(), 1);
    assert_eq!(
        open(&path).chart_data(FIRST, 2).unwrap().cells[1][1],
        Some(Cell::Number(40.0))
    );

    while edit.undo().is_some() {}
    save(&mut edit);
    let undone = parts(&path);
    for (name, bytes) in &before {
        assert_eq!(undone.get(name), Some(bytes), "{name}");
    }
}

#[test]
fn each_new_kind_is_inserted_moved_saved_and_taken_away() {
    let path = Builder::new(vec![Slide::with("")]).file();
    let mut edit = open(&path);
    let object = |op| Op::Object { slide: FIRST, op };
    let mut made = Vec::new();
    for kind in ALL_KINDS {
        let at: ObjectOp = serde_json::from_value(serde_json::json!({
            "type": "insertChart", "kind": kind, "at": [10.0, 10.0, 400.0, 300.0]
        }))
        .unwrap();
        let changed = edit.apply(object(at)).unwrap();
        let shape = changed.shapes[0];
        assert!(!made.contains(&shape));
        made.push(shape);
        assert!(
            edit.chart_data(FIRST, shape).unwrap().cells.len() > 1,
            "{kind:?}"
        );
        edit.apply(object(ObjectOp::Move {
            shapes: vec![shape],
            by: (5.0, 5.0),
        }))
        .unwrap();
        let drawn = edit.deck_mut().layers(FIRST).unwrap();
        assert!(drawn.layers.len() > made.len(), "{kind:?}");
    }
    assert!(
        edit.deck().problems().is_empty(),
        "{:?}",
        edit.deck().problems()
    );
    save(&mut edit);
    let mut again = open(&path);
    for &shape in &made {
        again.chart_data(FIRST, shape).unwrap();
    }
    let moved = String::from_utf8(parts(&path)["ppt/slides/slide1.xml"].clone()).unwrap();
    // Both what newer and older programs show moved.
    assert!(!moved.contains("<a:off x=\"127000\" y=\"127000\"/>"));
    again
        .apply(object(ObjectOp::Delete { shapes: made }))
        .unwrap();
    save(&mut again);
    let left = parts(&path);
    assert!(
        !left
            .keys()
            .any(|k| k.contains("chart") || k.ends_with(".xlsx")),
        "{:?}",
        left.keys()
    );
    assert!(!String::from_utf8(left["ppt/slides/slide1.xml"].clone())
        .unwrap()
        .contains("AlternateContent"));
}

/// How many letters `steps` draw.
fn glyphs(steps: &[Step]) -> usize {
    steps
        .iter()
        .map(|step| match step {
            Step::Glyphs { glyphs, .. } => glyphs.len(),
            Step::Group { steps, .. } => self::glyphs(steps),
            _ => 0,
        })
        .sum()
}

/// The letters drawn on the first slide of a chart whose one category is a
/// date in Excel's built-in short format, and what is said of the deck.
fn dated(short_date: Option<&str>) -> (usize, Vec<String>) {
    let mut builder = builder();
    let dated = chart()
        .replace("c:strRef", "c:numRef")
        .replace(
            "<c:f>Sheet1!$A$2</c:f></c:numRef>",
            "<c:f>Sheet1!$A$2</c:f><c:numCache><c:formatCode>m/d/yyyy</c:formatCode>\
             <c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>45000</c:v></c:pt></c:numCache></c:numRef>",
        )
        .replace(
            "</c:ser></c:barChart>",
            "</c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>\
             <c:catAx><c:axId val=\"1\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:catAx>\
             <c:valAx><c:axId val=\"2\"/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/></c:valAx>",
        );
    builder.parts[0].1 = dated.into_bytes();
    let options = OpenOptions {
        short_date: short_date.map(str::to_owned),
        ..OpenOptions::default()
    };
    let mut deck = builder.open_with(&options);
    let drawn = deck.layers(FIRST).unwrap();
    let letters = drawn.layers.iter().map(|l| glyphs(&l.scene.steps)).sum();
    let problems = deck.problems().iter().map(|p| p.what.clone()).collect();
    (letters, problems)
}

#[test]
fn a_chart_date_is_drawn_as_the_system_writes_dates() {
    let (filed, none) = dated(None);
    let (british, ok) = dated(Some("dd/MM/yyyy"));
    let (american, _) = dated(Some("M/d/yyyy"));
    // 15/03/2023 has a letter more than 3/15/2023.
    assert_eq!(british, filed + 1);
    assert_eq!(american, filed);
    assert!(none.is_empty() && ok.is_empty(), "{none:?} {ok:?}");
}

#[test]
fn a_system_date_that_cannot_be_read_is_said_and_the_file_is_followed() {
    let (filed, _) = dated(None);
    let (refused, problems) = dated(Some("soon"));
    assert_eq!(filed, refused);
    assert_eq!(problems.len(), 1, "{problems:?}");
}
