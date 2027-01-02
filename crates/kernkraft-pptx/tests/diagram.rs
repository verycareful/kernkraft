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
    diagram_gallery, Deck, DiagramOp, EditSession, Kind, ObjectOp, Op, OpenOptions, Place,
    PptxError, Saved, SlideId,
};
use kernkraft_scene::Step;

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

/// Inserts one of Kern's layouts and gives the new frame's id.
fn insert(edit: &mut EditSession, layout: &str) -> u32 {
    let at = kernkraft_scene::Rect {
        x: 20.0,
        y: 20.0,
        width: 600.0,
        height: 400.0,
    };
    let made = edit
        .apply(Op::Object {
            slide: FIRST,
            op: ObjectOp::InsertDiagram {
                layout: layout.to_owned(),
                at,
            },
        })
        .unwrap();
    made.shapes[0]
}

fn of(edit: &mut EditSession, shape: u32, op: DiagramOp) {
    edit.apply(Op::Diagram {
        slide: FIRST,
        shape,
        op,
    })
    .unwrap();
}

fn texts(edit: &EditSession, shape: u32) -> Vec<String> {
    let data = edit.diagram(FIRST, shape).unwrap();
    data.items.into_iter().map(|i| i.text).collect()
}

fn part_names(path: &Path) -> Vec<String> {
    parts(path)
        .into_keys()
        .filter(|n| n.starts_with("ppt/diagrams/"))
        .collect()
}

#[test]
fn an_inserted_diagram_is_written_whole_and_undo_takes_all_of_it_back() {
    let path = Builder::new(vec![Slide::with("")]).file();
    let before = parts(&path);
    let mut edit = open(&path);
    let shape = insert(&mut edit, "urn:kern:diagram/layout/tiles");
    // Two tiles to a row, the third below.
    let mut drawn = shown(edit.deck_mut());
    drawn.sort();
    assert_eq!(drawn, ["Item 1", "Item 2", "Item 3"]);
    save(&mut edit);
    assert_eq!(
        part_names(&path),
        [
            "ppt/diagrams/colors1.xml",
            "ppt/diagrams/data1.xml",
            "ppt/diagrams/drawing1.xml",
            "ppt/diagrams/layout1.xml",
            "ppt/diagrams/quickStyle1.xml",
        ]
    );
    let mut again = open(&path);
    assert_eq!(texts(&again, shape), ["Item 1", "Item 2", "Item 3"]);
    let data = again.diagram(FIRST, shape).unwrap();
    assert_eq!(data.layout, "urn:kern:diagram/layout/tiles");
    assert_eq!(
        data.colours.as_deref(),
        Some("urn:kern:diagram/colours/accent1")
    );
    assert_eq!(data.style.as_deref(), Some("urn:kern:diagram/style/flat"));
    assert!(again.deck_mut().layers(FIRST).is_ok());
    assert!(
        again.deck().problems().is_empty(),
        "{:?}",
        again.deck().problems()
    );
    edit.undo().unwrap();
    save(&mut edit);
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
fn a_changed_layout_keeps_the_items_and_the_direction() {
    let path = Builder::new(vec![Slide::with("")]).file();
    let mut edit = open(&path);
    let shape = insert(&mut edit, "tiles");
    of(&mut edit, shape, DiagramOp::Reverse);
    of(
        &mut edit,
        shape,
        DiagramOp::SetLayout {
            layout: "bars".to_owned(),
        },
    );
    let data = edit.diagram(FIRST, shape).unwrap();
    assert_eq!(data.layout, "urn:kern:diagram/layout/bars");
    assert!(data.reversed);
    assert_eq!(texts(&edit, shape), ["Item 1", "Item 2", "Item 3"]);
    of(
        &mut edit,
        shape,
        DiagramOp::SetColours {
            colours: "dark".to_owned(),
        },
    );
    of(
        &mut edit,
        shape,
        DiagramOp::SetStyle {
            style: "soft".to_owned(),
        },
    );
    let data = edit.diagram(FIRST, shape).unwrap();
    assert_eq!(
        data.colours.as_deref(),
        Some("urn:kern:diagram/colours/dark")
    );
    assert_eq!(data.style.as_deref(), Some("urn:kern:diagram/style/soft"));
    save(&mut edit);
    // One part of each kind: those replaced are gone.
    assert_eq!(part_names(&path).len(), 5, "{:?}", part_names(&path));
}

#[test]
fn every_layout_of_the_gallery_inserts_and_draws() {
    let gallery = diagram_gallery();
    assert_eq!(gallery.layouts.len(), 24);
    let mut edit = EditSession::new(Builder::new(vec![Slide::with("")]).open());
    let shape = insert(&mut edit, "tiles");
    for layout in &gallery.layouts {
        of(
            &mut edit,
            shape,
            DiagramOp::SetLayout {
                layout: layout.id.clone(),
            },
        );
        assert!(edit.deck_mut().layers(FIRST).is_ok(), "{}", layout.id);
    }
    assert!(
        edit.deck().problems().is_empty(),
        "{:?}",
        edit.deck().problems()
    );
}

#[test]
fn a_layout_kern_does_not_have_is_refused() {
    let mut edit = EditSession::new(deck().open());
    let refused = change(
        &mut edit,
        DiagramOp::SetLayout {
            layout: "urn:microsoft.com/office/officeart/2005/8/layout/default".to_owned(),
        },
    );
    assert!(
        matches!(refused, Err(PptxError::BadValue(_))),
        "{refused:?}"
    );
    assert!(!edit.is_modified());
}

/// Lengths that differ by less than this, in points, are the same: a shape's
/// place is written in whole EMU and a diagram's text is placed before that.
const SAME: f64 = 0.001;

/// Each step as text: its kind, path and place.
fn describe(steps: &[Step], out: &mut Vec<String>) {
    for step in steps {
        match step {
            Step::Fill { path, .. } => out.push(format!("fill {path:?}")),
            Step::Stroke { path, .. } => out.push(format!("stroke {path:?}")),
            Step::Glyphs {
                transform, glyphs, ..
            } => out.push(format!("glyphs {glyphs:?} {transform:?}")),
            Step::Image { placement, .. } => out.push(format!("image {placement:?}")),
            Step::Group { steps, .. } => {
                out.push("group".to_owned());
                describe(steps, out);
                out.push("end".to_owned());
            }
        }
    }
}

/// What the layers of the first slide draw, the background's left out.
fn drawn(edit: &mut EditSession) -> Vec<String> {
    let drawing = edit.deck_mut().layers(FIRST).unwrap();
    let mut out = Vec::new();
    for layer in drawing.layers.iter().skip(1) {
        out.push(format!("layer {:?}", layer.rect));
        describe(&layer.scene.steps, &mut out);
    }
    out
}

/// A description split into its words and its numbers. A sine of a whole turn
/// is written with an exponent.
fn split(text: &str) -> (Vec<&str>, Vec<f64>) {
    let (mut words, mut numbers) = (Vec::new(), Vec::new());
    for token in text.split([' ', ',', '(', ')', '[', ']']) {
        match token.parse::<f64>() {
            Ok(number) => numbers.push(number),
            Err(_) => words.push(token),
        }
    }
    (words, numbers)
}

/// Whether two descriptions read alike, their numbers within [`SAME`].
fn alike(one: &str, other: &str) -> bool {
    let ((a_words, a), (b_words, b)) = (split(one), split(other));
    a_words == b_words && a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| (a - b).abs() < SAME)
}

fn to_shapes_looks_the_same(layout: &str) {
    let mut edit = EditSession::new(Builder::new(vec![Slide::with("")]).open());
    let shape = insert(&mut edit, layout);
    let before = drawn(&mut edit);
    of(&mut edit, shape, DiagramOp::ToShapes);
    let after = drawn(&mut edit);
    assert!(edit.diagram(FIRST, shape).is_err(), "{layout}");
    assert_eq!(before.len(), after.len(), "{layout}");
    for (old, new) in before.iter().zip(&after) {
        assert!(alike(old, new), "{layout}:\n{old}\n{new}");
    }
}

#[test]
fn a_diagram_turned_into_shapes_looks_the_same() {
    // Plain boxes and arrows, lines, and text turned from its shape.
    for layout in ["steps-across", "columns", "tree-down", "inverted-pyramid"] {
        to_shapes_looks_the_same(layout);
    }
}

#[test]
fn shapes_made_from_a_diagram_are_saved_without_its_parts() {
    let path = Builder::new(vec![Slide::with("")]).file();
    let mut edit = open(&path);
    let shape = insert(&mut edit, "inverted-pyramid");
    of(&mut edit, shape, DiagramOp::ToShapes);
    save(&mut edit);
    assert!(part_names(&path).is_empty(), "{:?}", part_names(&path));
    let mut again = open(&path);
    // Each level's text stands upright in a box of its own on the turned
    // shape.
    let mut words = shown(again.deck_mut());
    words.sort();
    assert_eq!(words, ["Item 1", "Item 2", "Item 3"]);
    let drawing = again.deck_mut().layers(FIRST).unwrap();
    assert!(drawing.texts.iter().flat_map(|t| &t.lines).count() == 3);
}

/// A text box of three paragraphs, the second a level below the first, the
/// first in bold.
fn listed() -> Slide {
    Slide::with(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"5\" name=\"Body &amp; soul\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr><a:xfrm><a:off x=\"127000\" y=\"127000\"/><a:ext cx=\"7620000\" cy=\"3810000\"/></a:xfrm></p:spPr>\
         <p:txBody><a:bodyPr/><a:lstStyle/>\
         <a:p><a:r><a:rPr b=\"1\" sz=\"4000\"/><a:t>Plan</a:t></a:r></a:p>\
         <a:p><a:pPr lvl=\"1\"/><a:r><a:t>Draft</a:t></a:r></a:p>\
         <a:p/><a:p><a:r><a:t>Ship</a:t></a:r></a:p></p:txBody></p:sp>",
    )
}

#[test]
fn a_shapes_paragraphs_become_a_diagrams_items() {
    let path = Builder::new(vec![listed()]).file();
    let before = parts(&path);
    let mut edit = open(&path);
    of(
        &mut edit,
        5,
        DiagramOp::FromText {
            layout: "tiles".to_owned(),
        },
    );
    let data = edit.diagram(FIRST, 5).unwrap();
    assert_eq!(data.items.len(), 2);
    assert_eq!(data.items[0].text, "Plan");
    assert_eq!(data.items[0].children[0].text, "Draft");
    assert_eq!(data.items[1].text, "Ship");
    save(&mut edit);
    let data = String::from_utf8(parts(&path)["ppt/diagrams/data1.xml"].clone()).unwrap();
    // The look stays, the size is the layout's to set.
    assert!(data.contains("<a:rPr b=\"1\"/><a:t>Plan</a:t>"), "{data}");
    assert!(!data.contains("sz=\"4000\""), "{data}");
    let mut again = open(&path);
    assert_eq!(texts(&again, 5), ["Plan", "Ship"]);
    let _ = again.deck_mut().layers(FIRST).unwrap();
    assert!(
        again.deck().problems().is_empty(),
        "{:?}",
        again.deck().problems()
    );
    edit.undo().unwrap();
    save(&mut edit);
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
fn a_shape_with_no_words_does_not_become_a_diagram() {
    let mut edit = EditSession::new(deck().open());
    let refused = change(
        &mut edit,
        DiagramOp::FromText {
            layout: "tiles".to_owned(),
        },
    );
    assert!(
        matches!(refused, Err(PptxError::Unsupported(_))),
        "{refused:?}"
    );
    assert!(!edit.is_modified());
}

#[test]
fn an_edit_of_a_pasted_or_duplicated_diagram_leaves_the_first_alone() {
    let mut edit = EditSession::new(Builder::new(vec![Slide::with("")]).open());
    let shape = insert(&mut edit, "tiles");
    let copied = edit.copy(FIRST, &[shape]).unwrap();
    let pasted = edit
        .apply(Op::Object {
            slide: FIRST,
            op: ObjectOp::Paste {
                data: copied.into(),
                by: None,
            },
        })
        .unwrap()
        .shapes[0];
    edit.apply(Op::Slides(kernkraft_pptx::SlideOp::Duplicate {
        slides: vec![FIRST],
    }))
    .unwrap();
    let duplicate = edit.deck().slides().nth(1).unwrap().id;
    let first = edit.diagram(FIRST, pasted).unwrap().items[0].id.clone();
    of(&mut edit, pasted, set_text(&first, "Changed"));
    assert_eq!(texts(&edit, pasted)[0], "Changed");
    assert_eq!(texts(&edit, shape)[0], "Item 1");
    let there = |edit: &EditSession, shape| {
        edit.diagram(duplicate, shape).unwrap().items[0]
            .text
            .clone()
    };
    assert_eq!(there(&edit, pasted), "Item 1");
}

#[test]
fn an_item_of_a_picture_layout_is_given_its_picture() {
    let path = deck().file();
    let mut edit = open(&path);
    let shape = insert(&mut edit, "picture-tiles");
    let point = edit.diagram(FIRST, shape).unwrap().items[0].id.clone();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 0, 0, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let data: std::sync::Arc<[u8]> = png.into_inner().into();
    of(
        &mut edit,
        shape,
        DiagramOp::SetPicture {
            point: point.clone(),
            data: data.clone(),
        },
    );
    // Given again, it takes the place of the first.
    of(&mut edit, shape, DiagramOp::SetPicture { point, data });
    save(&mut edit);
    let saved = parts(&path);
    let drawing = String::from_utf8(saved[&drawings(&path)[0]].clone()).unwrap();
    assert_eq!(drawing.matches("<a:blipFill>").count(), 1, "{drawing}");
    // The drawing relates the picture it names.
    let rels = drawings(&path)[0].replace("diagrams/", "diagrams/_rels/") + ".rels";
    let rels = String::from_utf8(saved[&rels].clone()).unwrap();
    assert!(rels.contains("relationships/image"), "{rels}");
    assert!(parts_of(&path).iter().any(|n| n.starts_with("ppt/media/")));

    let mut edit = open(&path);
    let plain = insert(&mut edit, "tiles");
    let point = edit.diagram(FIRST, plain).unwrap().items[0].id.clone();
    let refused = change_of(
        &mut edit,
        plain,
        DiagramOp::SetPicture {
            point,
            data: vec![0].into(),
        },
    );
    assert!(
        matches!(refused, Err(PptxError::Unsupported(_))),
        "{refused:?}"
    );
}

fn change_of(edit: &mut EditSession, shape: u32, op: DiagramOp) -> Result<(), PptxError> {
    edit.apply(Op::Diagram {
        slide: FIRST,
        shape,
        op,
    })
    .map(|_| ())
}

fn parts_of(path: &Path) -> Vec<String> {
    parts(path).into_keys().collect()
}
