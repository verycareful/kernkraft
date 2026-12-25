// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! SmartArt in a slide (ECMA-376 Part 1, 21.4).

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use common::{Builder, Slide};
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    Deck, DiagramOp, EditSession, Kind, ObjectOp, Op, OpenOptions, Place, PptxError, Saved, SlideId,
};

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
         <dgm:varLst><dgm:dir/></dgm:varLst><dgm:choose name=\"way\">\
         <dgm:if name=\"norm\" func=\"var\" arg=\"dir\" op=\"equ\" val=\"norm\"><dgm:alg type=\"lin\"/></dgm:if>\
         <dgm:else name=\"rev\"><dgm:alg type=\"lin\"><dgm:param type=\"linDir\" val=\"fromR\"/></dgm:alg></dgm:else>\
         </dgm:choose><dgm:constrLst>\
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

fn save(edit: &mut EditSession) {
    assert_eq!(edit.save(&[]).unwrap(), Saved::Written);
}

fn change(edit: &mut EditSession, op: DiagramOp) -> Result<(), PptxError> {
    edit.apply(Op::Diagram {
        slide: FIRST,
        shape: 4,
        op,
    })
    .map(|_| ())
}

fn set_text(point: &str, text: &str) -> DiagramOp {
    DiagramOp::SetText {
        point: point.to_owned(),
        text: text.to_owned(),
    }
}

/// The words drawn on the first slide, each with its left edge, left to right.
fn words(deck: &mut Deck) -> Vec<(String, f64)> {
    let drawing = deck.layers(FIRST).unwrap();
    let mut words: Vec<(String, f64)> = drawing
        .texts
        .iter()
        .flat_map(|t| t.lines.iter())
        .map(|l| (l.text.clone(), l.rect.x))
        .collect();
    words.sort_by(|a, b| a.1.total_cmp(&b.1));
    words
}

fn shown(deck: &mut Deck) -> Vec<String> {
    words(deck).into_iter().map(|w| w.0).collect()
}

fn drawings(path: &Path) -> Vec<String> {
    parts(path)
        .into_keys()
        .filter(|n| n.starts_with("ppt/diagrams/drawing"))
        .collect()
}

#[test]
fn the_text_pane_gives_the_items() {
    let edit = EditSession::new(deck().open());
    let data = edit.diagram(FIRST, 4).unwrap();
    assert_eq!(data.layout, "test");
    assert!(!data.reversed);
    let items: Vec<(&str, &str)> = data
        .items
        .iter()
        .map(|i| (i.id.as_str(), i.text.as_str()))
        .collect();
    assert_eq!(items, [("1", "North"), ("2", "South")]);
}

#[test]
fn an_edit_stores_a_new_drawing_and_undo_gives_the_first_parts_back() {
    let path = deck().file();
    let before = parts(&path);
    let mut edit = open(&path);
    change(&mut edit, set_text("1", "East")).unwrap();
    change(
        &mut edit,
        DiagramOp::AddPoint {
            near: Some("2".to_owned()),
            place: Place::After,
            text: "West".to_owned(),
        },
    )
    .unwrap();
    assert_eq!(shown(edit.deck_mut()), ["East", "South", "West"]);
    assert!(
        edit.deck().problems().is_empty(),
        "{:?}",
        edit.deck().problems()
    );
    save(&mut edit);
    let after = parts(&path);
    assert_eq!(drawings(&path).len(), 1, "{:?}", after.keys());
    let data = String::from_utf8(after["ppt/diagrams/data1.xml"].clone()).unwrap();
    assert!(data.contains("dataModelExt"), "{data}");
    let slide = String::from_utf8(after["ppt/slides/_rels/slide1.xml.rels"].clone()).unwrap();
    assert!(slide.contains("diagramDrawing"), "{slide}");
    // Reopened, the stored drawing is what is shown.
    let mut again = open(&path);
    assert_eq!(shown(again.deck_mut()), ["East", "South", "West"]);
    assert!(again.deck().problems().is_empty());
    change(
        &mut again,
        DiagramOp::RemovePoint {
            point: "2".to_owned(),
        },
    )
    .unwrap();
    assert_eq!(shown(again.deck_mut()), ["East", "West"]);
    save(&mut again);
    assert_eq!(drawings(&path).len(), 1);
    while edit.undo().is_some() {}
    assert_eq!(shown(edit.deck_mut()), ["North", "South"]);
    fs::write(&path, deck().bytes()).unwrap();
    let mut fresh = open(&path);
    change(&mut fresh, set_text("1", "East")).unwrap();
    save(&mut fresh);
    fresh.undo().unwrap();
    save(&mut fresh);
    let now = parts(&path);
    assert_eq!(
        now.keys().collect::<Vec<_>>(),
        before.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &before {
        assert_eq!(&now[name], bytes, "{name}");
    }
}

#[test]
fn an_edit_that_changes_nothing_stores_no_drawing() {
    let mut edit = EditSession::new(deck().open());
    change(&mut edit, set_text("1", "North")).unwrap();
    assert!(!edit.is_modified());
}

#[test]
fn reversing_turns_the_row_round() {
    let mut edit = EditSession::new(deck().open());
    change(&mut edit, DiagramOp::Reverse).unwrap();
    assert_eq!(shown(edit.deck_mut()), ["South", "North"]);
    assert!(edit.diagram(FIRST, 4).unwrap().reversed);
    change(&mut edit, DiagramOp::Reverse).unwrap();
    assert_eq!(shown(edit.deck_mut()), ["North", "South"]);
}

#[test]
fn a_refused_edit_leaves_the_deck_as_it_was() {
    let mut edit = EditSession::new(deck().open());
    let demoted = change(
        &mut edit,
        DiagramOp::Demote {
            point: "1".to_owned(),
        },
    );
    assert!(
        matches!(demoted, Err(PptxError::Unsupported(_))),
        "{demoted:?}"
    );
    assert!(!edit.is_modified());
}

#[test]
fn a_resized_diagram_is_laid_out_anew() {
    let mut edit = EditSession::new(deck().open());
    change(&mut edit, set_text("1", "East")).unwrap();
    let wide = words(edit.deck_mut())[1].1;
    edit.apply(Op::Object {
        slide: FIRST,
        op: ObjectOp::Resize {
            shape: 4,
            to: kernkraft_scene::Rect {
                x: 0.0,
                y: 0.0,
                width: 300.0,
                height: 200.0,
            },
        },
    })
    .unwrap();
    let narrow = words(edit.deck_mut())[1].1;
    assert!(narrow < wide / 1.5, "{wide} then {narrow}");
}

#[test]
fn a_deleted_diagram_leaves_no_part_of_itself_in_the_file() {
    let path = deck().file();
    let mut edit = open(&path);
    change(&mut edit, set_text("1", "East")).unwrap();
    save(&mut edit);
    edit.apply(Op::Object {
        slide: FIRST,
        op: ObjectOp::Delete { shapes: vec![4] },
    })
    .unwrap();
    save(&mut edit);
    let left: Vec<String> = parts(&path)
        .into_keys()
        .filter(|n| n.contains("diagrams/"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}
