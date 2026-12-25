// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tables: rows that grow, merged cells, styles and which border wins.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{element, parse, theme, NAMESPACE};
use kernkraft_drawing::{
    table_steps, table_style, ColourMap, DrawnTable, Frame, Palette, Surroundings, TableSource,
    TextContext, Theme,
};
use kernkraft_font::FontList;
use kernkraft_opc::XmlDoc;
use kernkraft_scene::{Paint, Rect, Rgba, Step};
use kernkraft_typeset::fonts::FontSet;

const COLUMN: f64 = 100.0;
const ROW: f64 = 30.0;

fn text(words: &str) -> String {
    format!("<a:txBody><a:bodyPr/><a:p><a:r><a:t>{words}</a:t></a:r></a:p></a:txBody>")
}

fn cell(attributes: &str, words: &str, properties: &str) -> String {
    format!(
        "<a:tc {attributes}>{}<a:tcPr>{properties}</a:tcPr></a:tc>",
        text(words)
    )
}

/// A table of columns 100 pt wide and rows 30 pt high, at (10, 20).
fn table(flags: &str, rows: &[Vec<String>]) -> XmlDoc {
    let columns = rows[0].len();
    let grid = "<a:gridCol w=\"1270000\"/>".repeat(columns);
    let rows: String = rows
        .iter()
        .map(|cells| format!("<a:tr h=\"381000\">{}</a:tr>", cells.concat()))
        .collect();
    element(
        "tbl",
        "",
        &format!("<a:tblPr {flags}/><a:tblGrid>{grid}</a:tblGrid>{rows}"),
    )
}

fn style(parts: &str) -> XmlDoc {
    parse(&format!(
        "<a:tblStyleLst xmlns:a=\"{NAMESPACE}\" def=\"{{A}}\"><a:tblStyle styleId=\"{{A}}\" styleName=\"t\">{parts}</a:tblStyle></a:tblStyleLst>"
    ))
}

fn fill(rgb: &str) -> String {
    format!("<a:solidFill><a:srgbClr val=\"{rgb}\"/></a:solidFill>")
}

fn border(side: &str, rgb: &str) -> String {
    format!(
        "<a:{side}><a:ln w=\"12700\">{}</a:ln></a:{side}>",
        fill(rgb)
    )
}

/// A border a cell says itself: the element is the line.
fn own(side: &str, rgb: &str) -> String {
    format!("<a:{side} w=\"12700\">{}</a:{side}>", fill(rgb))
}

fn part(name: &str, fill_rgb: Option<&str>, borders: &str, text: &str) -> String {
    let fill = fill_rgb.map_or(String::new(), |rgb| {
        format!("<a:fill>{}</a:fill>", fill(rgb))
    });
    format!("<a:{name}>{text}<a:tcStyle><a:tcBdr>{borders}</a:tcBdr>{fill}</a:tcStyle></a:{name}>")
}

fn drawn(table: &XmlDoc, style: Option<&XmlDoc>) -> DrawnTable {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let around = Surroundings {
        palette: Palette::new(&theme.colours, ColourMap::default()),
        frame: Frame::upright(Rect {
            x: 10.0,
            y: 20.0,
            width: 0.0,
            height: 0.0,
        }),
        group: None,
        pictures: &|_| None,
    };
    table_steps(
        &TableSource {
            doc: table,
            table: table.root(),
            style: style.map(|doc| (doc, table_style(doc, "{A}").unwrap())),
            inherited: &[],
        },
        &TextContext {
            theme: &theme,
            fonts: &fonts,
            fields: &|_| None,
            pictures: &|_| None,
        },
        &fonts,
        &around,
    )
    .unwrap()
}

fn solid(rgb: [u8; 3]) -> Paint {
    Paint::Solid(Rgba::opaque(rgb[0], rgb[1], rgb[2]))
}

/// The bounds of each fill of this colour.
fn fills(table: &DrawnTable, rgb: [u8; 3]) -> Vec<(f64, f64, f64, f64)> {
    table
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Fill { path, paint, .. } if *paint == solid(rgb) => Some(corners(path)),
            _ => None,
        })
        .collect()
}

/// The ends of each line of this colour.
fn lines(table: &DrawnTable, rgb: [u8; 3]) -> Vec<(f64, f64, f64, f64)> {
    table
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Stroke { path, paint, .. } if *paint == solid(rgb) => Some(corners(path)),
            _ => None,
        })
        .collect()
}

fn corners(path: &kernkraft_scene::Path) -> (f64, f64, f64, f64) {
    use kernkraft_scene::Segment;
    let points = path.segments.iter().filter_map(|s| match *s {
        Segment::MoveTo(p) | Segment::LineTo(p) => Some(p),
        _ => None,
    });
    points.fold(
        (f64::MAX, f64::MAX, f64::MIN, f64::MIN),
        |(a, b, c, d), (x, y)| (a.min(x), b.min(y), c.max(x), d.max(y)),
    )
}

#[test]
fn row_grows_to_its_text() {
    let long = "a line that is long enough to wrap over and over in one narrow cell of a table";
    let doc = table(
        "",
        &[
            vec![cell("", long, &fill("FF0000")), cell("", "x", "")],
            vec![cell("", "y", ""), cell("", "z", "")],
        ],
    );
    let out = drawn(&doc, None);
    assert!(out.rows[0] > 3.0 * ROW, "{:?}", out.rows);
    assert_eq!(out.rows[1], ROW);
    let filled = fills(&out, [255, 0, 0]);
    assert_eq!(filled, [(10.0, 20.0, 10.0 + COLUMN, 20.0 + out.rows[0])]);
}

#[test]
fn a_cell_over_two_rows_grows_the_last_of_them() {
    let long = "a line that is long enough to wrap over and over in one narrow cell of a table";
    let doc = table(
        "",
        &[
            vec![cell("rowSpan=\"2\"", long, ""), cell("", "x", "")],
            vec![cell("vMerge=\"1\"", "", ""), cell("", "z", "")],
        ],
    );
    let out = drawn(&doc, None);
    assert_eq!(out.rows[0], ROW);
    assert!(out.rows[1] > 2.0 * ROW, "{:?}", out.rows);
}

#[test]
fn merged_cells_take_the_origin_cells_borders() {
    let origin = format!("{}{}", own("lnB", "FF0000"), own("lnR", "0000FF"));
    let covered = format!("{}{}", own("lnB", "00FF00"), own("lnL", "00FF00"));
    let doc = table(
        "",
        &[vec![
            cell("gridSpan=\"2\"", "x", &origin),
            cell("hMerge=\"1\"", "", &covered),
        ]],
    );
    let out = drawn(&doc, None);
    let y = 20.0 + ROW;
    assert_eq!(
        lines(&out, [255, 0, 0]),
        [
            (10.0, y, 10.0 + COLUMN, y),
            (10.0 + COLUMN, y, 10.0 + 2.0 * COLUMN, y)
        ]
    );
    // The right side of the merged cell, not of its first column.
    let x = 10.0 + 2.0 * COLUMN;
    assert_eq!(lines(&out, [0, 0, 255]), [(x, 20.0, x, y)]);
    assert!(lines(&out, [0, 255, 0]).is_empty());
}

#[test]
fn a_style_fills_its_first_row_and_bands_those_below() {
    let parts = [
        part("wholeTbl", Some("111111"), "", ""),
        part("band1H", Some("222222"), "", ""),
        part(
            "firstRow",
            Some("333333"),
            "",
            "<a:tcTxStyle b=\"on\"><a:srgbClr val=\"FFFF00\"/></a:tcTxStyle>",
        ),
    ]
    .concat();
    let row = || vec![cell("", "x", "")];
    let doc = table(
        "firstRow=\"1\" bandRow=\"1\"",
        &[row(), row(), row(), row()],
    );
    let out = drawn(&doc, Some(&style(&parts)));
    let tops = |rgb| fills(&out, rgb).iter().map(|f| f.1).collect::<Vec<_>>();
    assert_eq!(tops([0x33; 3]), [20.0]);
    assert_eq!(tops([0x22; 3]), [20.0 + ROW, 20.0 + 3.0 * ROW]);
    assert_eq!(tops([0x11; 3]), [20.0 + 2.0 * ROW]);
    // The first row's text takes the style's colour.
    assert!(out
        .steps
        .iter()
        .any(|s| matches!(s, Step::Glyphs { paint, .. } if *paint == solid([255, 255, 0]))));
}

#[test]
fn a_cells_own_border_stands_over_the_styles_and_its_neighbours_style() {
    let borders = [
        border("left", "000000"),
        border("right", "000000"),
        border("top", "000000"),
        border("bottom", "000000"),
        border("insideV", "808080"),
    ]
    .concat();
    let parts = part("wholeTbl", None, &borders, "");
    let doc = table(
        "",
        &[vec![
            cell("", "x", &own("lnR", "FF0000")),
            cell("", "y", ""),
        ]],
    );
    let out = drawn(&doc, Some(&style(&parts)));
    let x = 10.0 + COLUMN;
    assert_eq!(lines(&out, [255, 0, 0]), [(x, 20.0, x, 20.0 + ROW)]);
    assert!(lines(&out, [128, 128, 128]).is_empty());
    assert_eq!(lines(&out, [0, 0, 0]).len(), 6, "the outer edges");
}

#[test]
fn a_right_to_left_table_starts_at_the_right() {
    let doc = table(
        "rtl=\"1\"",
        &[vec![cell("", "x", &fill("FF0000")), cell("", "y", "")]],
    );
    let out = drawn(&doc, None);
    assert_eq!(fills(&out, [255, 0, 0])[0].0, 10.0 + COLUMN);
}
