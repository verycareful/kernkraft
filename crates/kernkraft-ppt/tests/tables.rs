// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A group marked as a table (MS-ODRAW sections 2.2.59 and 2.3.4.36) as
//! `a:tbl` (ECMA-376 Part 1, 21.1.3).

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kernkraft_pptx::SlideId;

const SLIDE: &str = "/ppt/slides/slide1.xml";

/// A cell or a border line of a table, in the table's coordinates.
fn child(kind: u16, id: u32, at: [i32; 4], properties: Vec<(u16, u32)>, text: &str) -> Vec<u8> {
    let textbox = if text.is_empty() {
        Vec::new()
    } else {
        vec![text_header(4), text_chars(text)]
    };
    shape(&ShapeSpec {
        kind,
        id,
        flags: 0xA02,
        child_anchor: Some(at),
        properties,
        textbox,
        ..ShapeSpec::default()
    })
}

/// A table of those shapes, 4608 master units wide and 768 tall.
fn table(flags: u32, children: Vec<Vec<u8>>) -> Vec<u8> {
    let group = shape(&ShapeSpec {
        id: 2051,
        flags: 0x201,
        group: Some([576, 576, 5184, 1344]),
        // A client anchor holds the top before the left.
        anchor: Some([576, 576, 5184, 1344]),
        tertiary: vec![(0x039F, flags)],
        ..ShapeSpec::default()
    });
    let mut records = vec![group];
    records.extend(children);
    container(0, 0xF003, &records)
}

/// Two rows of three columns: the first cell spans two columns, the last two
/// rows.
fn merged() -> Vec<Vec<u8>> {
    let red_fill = vec![(0x0181, 0x0000_00FF), (0x01BF, 0x0010_0010)];
    vec![
        child(1, 2052, [576, 576, 3648, 960], red_fill, "Wide"),
        child(1, 2053, [3648, 576, 5184, 1344], Vec::new(), "Tall"),
        child(1, 2054, [576, 960, 2112, 1344], vec![(0x0087, 1)], "Low"),
        child(1, 2055, [2112, 960, 3648, 1344], vec![(0x0081, 0)], ""),
    ]
}

fn open(shapes: Vec<u8>) -> (String, Vec<String>) {
    let mut made = presentation(vec![slide(&[shapes], &[])]);
    let (mut deck, lost) = read(&made.bytes()).unwrap();
    deck.layers(SlideId(256)).unwrap();
    let lost = lost.into_iter().map(|l| l.what).collect();
    (saved(deck, SLIDE), lost)
}

#[test]
fn a_table_takes_its_grid_and_merges_from_where_its_cells_lie() {
    let (xml, lost) = open(table(1, merged()));
    assert_eq!(lost, Vec::<String>::new());
    assert!(
        xml.contains("<p:cNvPr id=\"2051\" name=\"Table 2\""),
        "{xml}"
    );
    // Master units are 1587.5 EMU each.
    assert!(
        xml.contains(concat!(
            "<p:xfrm><a:off x=\"914400\" y=\"914400\"/>",
            "<a:ext cx=\"7315200\" cy=\"1219200\"/></p:xfrm>"
        )),
        "{xml}"
    );
    assert_eq!(xml.matches("<a:gridCol w=\"2438400\"").count(), 3, "{xml}");
    assert_eq!(xml.matches("<a:tr h=\"609600\">").count(), 2, "{xml}");
    let cells: Vec<&str> = xml
        .split("<a:tc")
        .skip(1)
        .filter(|c| c.starts_with('>') || c.starts_with(' '))
        .map(|c| c.split('>').next().unwrap())
        .collect();
    assert_eq!(
        cells,
        [
            " gridSpan=\"2\"",
            " hMerge=\"1\"",
            " rowSpan=\"2\"",
            "",
            "",
            " vMerge=\"1\""
        ],
        "{xml}"
    );
    for text in ["Wide", "Tall", "Low"] {
        assert_eq!(xml.matches(text).count(), 1, "{text}: {xml}");
    }
    assert!(xml.contains("<a:srgbClr val=\"FF0000\""), "{xml}");
    assert!(xml.contains("<a:tcPr anchor=\"ctr\">"), "{xml}");
    assert!(xml.contains("<a:tcPr marL=\"0\">"), "{xml}");
    assert!(
        xml.contains("<a:tblPr/>") || xml.contains("<a:tblPr></a:tblPr>"),
        "{xml}"
    );
}

#[test]
fn a_border_line_goes_to_the_cells_on_both_its_sides() {
    let mut shapes = merged();
    // Green, 25400 EMU wide, along the middle: under the top row's first
    // cell and over both cells below it.
    let line = vec![
        (0x01C0, 0x0000_FF00),
        (0x01CB, 25_400),
        (0x01FF, 0x0008_0008),
    ];
    shapes.push(child(20, 2056, [576, 960, 3648, 960], line, ""));
    let (xml, lost) = open(table(1 | 4, shapes));
    assert_eq!(lost, Vec::<String>::new());
    assert!(xml.contains("<a:tblPr rtl=\"1\""), "{xml}");
    assert_eq!(xml.matches("<a:lnB w=\"25400\"").count(), 2, "{xml}");
    assert_eq!(xml.matches("<a:lnT w=\"25400\"").count(), 2, "{xml}");
    assert_eq!(xml.matches("<a:lnL").count(), 0, "{xml}");
    assert!(!xml.contains("<p:cxnSp>"), "{xml}");
}

#[test]
fn shapes_that_make_no_grid_are_drawn_as_they_are() {
    // Two cells over the same place, and a line off every edge.
    let over = vec![
        child(1, 2052, [576, 576, 3648, 960], Vec::new(), "One"),
        child(1, 2053, [2112, 576, 5184, 960], Vec::new(), "Two"),
    ];
    let mut astray = merged();
    astray.push(child(20, 2056, [576, 1100, 5184, 1100], Vec::new(), ""));
    for shapes in [over, astray] {
        let (xml, lost) = open(table(1, shapes));
        assert_eq!(lost, ["a table, kept as the shapes that draw it"]);
        assert!(xml.contains("<p:grpSp>"), "{xml}");
        assert!(!xml.contains("<a:tbl>"), "{xml}");
    }
}

#[test]
fn a_group_not_marked_as_a_table_stays_a_group() {
    let (xml, lost) = open(table(0, merged()));
    assert_eq!(lost, Vec::<String>::new());
    assert!(xml.contains("<p:grpSp>"), "{xml}");
    assert!(!xml.contains("<a:tbl>"), "{xml}");
}
