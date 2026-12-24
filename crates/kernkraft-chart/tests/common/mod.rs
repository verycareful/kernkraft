// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Chart parts and workbooks made for the tests.

#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use std::sync::Arc;

use kernkraft_chart::Workbook;
use kernkraft_opc::{Archive, Limits, XmlDoc};

const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const SHEET: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

pub fn parse(xml: &str) -> XmlDoc {
    XmlDoc::parse(Arc::from(xml.as_bytes()), &Limits::default()).unwrap()
}

/// A chart part with `plot` in its plot area and `after` beside it.
pub fn chart(plot: &str, after: &str) -> String {
    format!(
        "<c:chartSpace xmlns:c=\"{CHART}\" xmlns:a=\"{DRAWING}\"><c:chart>\
         <c:plotArea>{plot}</c:plotArea>{after}</c:chart></c:chartSpace>"
    )
}

/// A workbook of one sheet: words in column A and in the first row, numbers
/// elsewhere, and empty cells left out.
pub fn workbook(rows: &[[&str; 2]]) -> Workbook {
    let mut strings = String::new();
    let mut count = 0;
    let mut data = String::new();
    for (y, row) in rows.iter().enumerate() {
        data.push_str(&format!("<row r=\"{}\">", y + 1));
        for (x, value) in row.iter().enumerate() {
            if value.is_empty() {
                continue;
            }
            let name = format!("{}{}", ['A', 'B'][x], y + 1);
            if x == 0 || y == 0 {
                data.push_str(&format!("<c r=\"{name}\" t=\"s\"><v>{count}</v></c>"));
                strings.push_str(&format!("<si><t>{value}</t></si>"));
                count += 1;
            } else {
                data.push_str(&format!("<c r=\"{name}\"><v>{value}</v></c>"));
            }
        }
        data.push_str("</row>");
    }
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
        "xl/sharedStrings.xml",
        format!("<sst xmlns=\"{SHEET}\">{strings}</sst>"),
    );
    set(
        "xl/worksheets/sheet1.xml",
        format!("<worksheet xmlns=\"{SHEET}\"><sheetData>{data}</sheetData></worksheet>"),
    );
    let bytes = archive.to_bytes(None).unwrap();
    Workbook::from_bytes(bytes, &Limits::default()).unwrap()
}

pub fn theme() -> String {
    let colours: String = [
        ("dk1", "000000"),
        ("lt1", "FFFFFF"),
        ("dk2", "000080"),
        ("lt2", "C0C0C0"),
        ("accent1", "00FF00"),
        ("accent2", "FF0000"),
        ("accent3", "0000FF"),
        ("accent4", "FFFF00"),
        ("accent5", "00FFFF"),
        ("accent6", "FF00FF"),
        ("hlink", "0000EE"),
        ("folHlink", "551A8B"),
    ]
    .iter()
    .map(|(name, rgb)| format!("<a:{name}><a:srgbClr val=\"{rgb}\"/></a:{name}>"))
    .collect();
    format!(
        "<a:theme xmlns:a=\"{DRAWING}\"><a:themeElements>\
         <a:clrScheme name=\"t\">{colours}</a:clrScheme>\
         <a:fontScheme name=\"t\">\
         <a:majorFont><a:latin typeface=\"Caladea\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>\
         <a:font script=\"Jpan\" typeface=\"Gothic\"/></a:majorFont>\
         <a:minorFont><a:latin typeface=\"Carlito\"/><a:ea typeface=\"Sun\"/><a:cs typeface=\"\"/>\
         <a:font script=\"Arab\" typeface=\"Naskh\"/></a:minorFont>\
         </a:fontScheme>\
         <a:fmtScheme name=\"t\">\
         <a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
         <a:solidFill><a:schemeClr val=\"phClr\"><a:shade val=\"50000\"/></a:schemeClr></a:solidFill>\
         <a:noFill/></a:fillStyleLst>\
         <a:lnStyleLst><a:ln w=\"12700\" cap=\"flat\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
         <a:prstDash val=\"solid\"/><a:miter lim=\"800000\"/></a:ln>\
         <a:ln w=\"25400\"/><a:ln w=\"38100\"/></a:lnStyleLst>\
         <a:effectStyleLst/>\
         <a:bgFillStyleLst><a:solidFill><a:schemeClr val=\"accent3\"/></a:solidFill></a:bgFillStyleLst>\
         </a:fmtScheme>\
         </a:themeElements></a:theme>"
    )
}
