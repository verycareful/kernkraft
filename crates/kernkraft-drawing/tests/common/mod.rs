// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Elements written by hand.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use kernkraft_opc::{Limits, XmlDoc};

pub const NAMESPACE: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

/// A document whose root is `a:<name>` holding `inner`.
pub fn element(name: &str, attributes: &str, inner: &str) -> XmlDoc {
    let text = format!("<a:{name} xmlns:a=\"{NAMESPACE}\" {attributes}>{inner}</a:{name}>");
    parse(&text)
}

pub fn parse(text: &str) -> XmlDoc {
    XmlDoc::parse(Arc::from(text.as_bytes()), &Limits::default()).unwrap()
}

/// A theme whose accents are pure colours and whose text is black on white.
#[allow(dead_code)]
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
        "<a:theme xmlns:a=\"{NAMESPACE}\"><a:themeElements>\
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
