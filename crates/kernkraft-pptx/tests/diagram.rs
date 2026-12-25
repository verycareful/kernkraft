// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! SmartArt in a slide (ECMA-376 Part 1, 21.4).

#![allow(clippy::unwrap_used)]

mod common;

use common::{Builder, Slide};
use kernkraft_pptx::{Kind, SlideId};

const FIRST: SlideId = SlideId(256);
const DGM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
const DML: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A deck of one slide with a diagram of two words in a row, 600 by 200
/// points, which stores no drawing of itself.
fn deck() -> Builder {
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"4\" name=\"Diagram\"/><p:cNvGraphicFramePr/>\
         <p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"7620000\" cy=\"2540000\"/></p:xfrm>\
         <a:graphic><a:graphicData uri=\"{DGM}\"><dgm:relIds xmlns:dgm=\"{DGM}\" xmlns:r=\"{REL}\" \
         r:dm=\"rId5\" r:lo=\"rId6\"/></a:graphicData></a:graphic></p:graphicFrame>"
    );
    let mut slide = Slide::with(&frame);
    for (id, kind, target) in [
        ("rId5", "diagramData", "../diagrams/data1.xml"),
        ("rId6", "diagramLayout", "../diagrams/layout1.xml"),
    ] {
        slide
            .rels
            .push((id.to_owned(), kind.to_owned(), target.to_owned()));
    }
    let word = |at: u32, words: &str| {
        (
            format!(
                "<dgm:pt modelId=\"{at}\"><dgm:t><a:bodyPr/><a:p><a:r><a:t>{words}</a:t></a:r></a:p></dgm:t></dgm:pt>"
            ),
            format!("<dgm:cxn modelId=\"c{at}\" srcId=\"0\" destId=\"{at}\" srcOrd=\"{at}\" destOrd=\"0\"/>"),
        )
    };
    let (first, second) = (word(1, "North"), word(2, "South"));
    let data = format!(
        "<dgm:dataModel xmlns:dgm=\"{DGM}\" xmlns:a=\"{DML}\"><dgm:ptLst><dgm:pt modelId=\"0\" type=\"doc\"/>\
         {}{}</dgm:ptLst><dgm:cxnLst>{}{}</dgm:cxnLst></dgm:dataModel>",
        first.0, second.0, first.1, second.1
    );
    let layout = format!(
        "<dgm:layoutDef xmlns:dgm=\"{DGM}\" uniqueId=\"test\"><dgm:layoutNode name=\"row\">\
         <dgm:alg type=\"lin\"/><dgm:constrLst>\
         <dgm:constr type=\"w\" for=\"ch\" ptType=\"node\" refType=\"w\" fact=\"0.4\"/>\
         <dgm:constr type=\"h\" for=\"ch\" ptType=\"node\" refType=\"h\"/></dgm:constrLst>\
         <dgm:forEach name=\"words\" axis=\"ch\" ptType=\"node\"><dgm:layoutNode name=\"word\">\
         <dgm:alg type=\"tx\"/><dgm:shape type=\"rect\"/><dgm:presOf axis=\"self\"/>\
         </dgm:layoutNode></dgm:forEach></dgm:layoutNode></dgm:layoutDef>"
    );
    let mut builder = Builder::new(vec![slide]);
    builder.parts = vec![
        ("ppt/diagrams/data1.xml".to_owned(), data.into_bytes()),
        ("ppt/diagrams/layout1.xml".to_owned(), layout.into_bytes()),
    ];
    builder
}

#[test]
fn a_diagram_with_no_stored_drawing_is_laid_out_from_its_definition() {
    let mut deck = deck().open();
    let drawing = deck.layers(FIRST).unwrap();
    assert_eq!(drawing.layers[1].kind, Kind::Diagram);
    // Two of 240 points in 600: the row starts 60 in.
    let words: Vec<(String, f64)> = drawing
        .texts
        .iter()
        .flat_map(|t| t.lines.iter())
        .map(|l| (l.text.clone(), l.rect.x))
        .collect();
    let shown: Vec<&str> = words.iter().map(|(w, _)| w.as_str()).collect();
    assert_eq!(shown, ["North", "South"]);
    assert!(words[0].1 > 60.0 && words[0].1 < 300.0, "{words:?}");
    assert!(words[1].1 > 300.0 && words[1].1 < 540.0, "{words:?}");
    let said: Vec<&str> = deck.problems().iter().map(|p| p.what.as_str()).collect();
    assert_eq!(
        said,
        ["SmartArt: laid out by Kern, as the file stores no drawing of it"]
    );
}
