// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Ink read from content parts, drawn, erased and saved. Places are worked
//! out by hand from the trace values (InkML 3.2.1).

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use common::{Builder, Slide, R};
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    Deck, EditSession, InkObject, InkPoint, Kind, ObjectOp, Op, OpenOptions, SlideId, SlideOp,
};
use kernkraft_scene::Rect;

const SLIDE: SlideId = SlideId(256);
const INK_PART: &str = "ppt/ink/ink1.xml";

/// An InkML file of one brush and the traces given, in the units PowerPoint
/// writes: a thousand to the centimetre.
fn inkml(brush: &str, channels: &str, traces: &[&str]) -> Vec<u8> {
    let traces: String = traces
        .iter()
        .map(|t| format!("<inkml:trace contextRef=\"#ctx0\" brushRef=\"#br0\">{t}</inkml:trace>"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <inkml:ink xmlns:inkml=\"http://www.w3.org/2003/InkML\"><inkml:definitions>\
         <inkml:context xml:id=\"ctx0\"><inkml:inkSource xml:id=\"inkSrc0\"><inkml:traceFormat>\
         <inkml:channel name=\"X\" type=\"integer\" units=\"cm\"/>\
         <inkml:channel name=\"Y\" type=\"integer\" units=\"cm\"/>{channels}</inkml:traceFormat>\
         <inkml:channelProperties>\
         <inkml:channelProperty channel=\"X\" name=\"resolution\" value=\"1000\" units=\"1/cm\"/>\
         <inkml:channelProperty channel=\"Y\" name=\"resolution\" value=\"1000\" units=\"1/cm\"/>\
         </inkml:channelProperties></inkml:inkSource></inkml:context>\
         <inkml:brush xml:id=\"br0\">{brush}</inkml:brush></inkml:definitions>{traces}</inkml:ink>"
    )
    .into_bytes()
}

fn property(name: &str, value: &str) -> String {
    format!("<inkml:brushProperty name=\"{name}\" value=\"{value}\"/>")
}

fn pen(colour: &str) -> String {
    format!(
        "<inkml:brushProperty name=\"width\" value=\"0.1\" units=\"cm\"/>\
         <inkml:brushProperty name=\"height\" value=\"0.1\" units=\"cm\"/>{}",
        property("color", colour)
    )
}

/// The ink as PowerPoint stores it: the content part, and a picture of it for
/// programs that know no ink.
fn ink_shape(id: u32, x: i64, y: i64, cx: i64, cy: i64, relation: &str) -> String {
    format!(
        "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
         <mc:Choice xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" Requires=\"p14\">\
         <p:contentPart p14:bwMode=\"auto\" r:id=\"{relation}\"><p14:nvContentPartPr>\
         <p14:cNvPr id=\"{id}\" name=\"Ink {id}\"/><p14:cNvContentPartPr/><p14:nvPr/></p14:nvContentPartPr>\
         <p14:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></p14:xfrm></p:contentPart></mc:Choice>\
         <mc:Fallback><p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Ink {id}\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>\
         <p:blipFill><a:blip r:embed=\"rIdPic\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
         <p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic></mc:Fallback></mc:AlternateContent>"
    )
}

/// A slide with one ink object, its picture and part.
fn with_ink(ink: Vec<u8>, frame: (i64, i64, i64, i64)) -> Builder {
    let (x, y, cx, cy) = frame;
    let mut slide = Slide::with(&ink_shape(5, x, y, cx, cy, "rIdInk"));
    slide.rels = vec![
        (
            "rIdInk".to_owned(),
            "customXml".to_owned(),
            "../ink/ink1.xml".to_owned(),
        ),
        (
            "rIdPic".to_owned(),
            "image".to_owned(),
            "../media/image1.png".to_owned(),
        ),
    ];
    let mut builder = Builder::new(vec![slide]);
    builder.parts = vec![
        (INK_PART.to_owned(), ink),
        ("ppt/media/image1.png".to_owned(), b"old picture".to_vec()),
    ];
    builder
}

/// 100 pt, in EMU.
const AT: i64 = 1_270_000;
/// A unit of the traces above, in EMU.
const UNIT: i64 = 360;

fn session(builder: &Builder) -> EditSession {
    EditSession::new(builder.open())
}

fn ink(edit: &EditSession) -> Vec<InkObject> {
    edit.deck().ink(SLIDE).unwrap()
}

/// The points of a stroke, in points.
fn places(object: &InkObject, stroke: usize) -> Vec<(f64, f64)> {
    object.strokes[stroke]
        .points
        .iter()
        .map(|p| (p.x, p.y))
        .collect()
}

fn near(a: &[(f64, f64)], b: &[(f64, f64)]) {
    assert_eq!(a.len(), b.len(), "{a:?} against {b:?}");
    for (p, q) in a.iter().zip(b) {
        assert!(
            (p.0 - q.0).abs() < 0.05 && (p.1 - q.1).abs() < 0.05,
            "{a:?} against {b:?}"
        );
    }
}

/// A trace point in slide points, for ink whose frame is at 100 pt.
fn at(u: i64, v: i64) -> (f64, f64) {
    let pt = |units: i64| (AT + units * UNIT) as f64 / 12700.0;
    (pt(u), pt(v))
}

fn apply(edit: &mut EditSession, op: ObjectOp) -> kernkraft_pptx::Changed {
    edit.apply(Op::Object { slide: SLIDE, op }).unwrap()
}

fn stroke(points: &[(f64, f64)]) -> ObjectOp {
    ObjectOp::AddStroke {
        points: points
            .iter()
            .map(|&(x, y)| InkPoint {
                x,
                y,
                pressure: None,
            })
            .collect(),
        colour: "E71224".to_owned(),
        width: 4.0,
        highlighter: false,
    }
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

fn target(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ink-{}-{name}", std::process::id()))
}

fn saved(edit: &mut EditSession, name: &str) -> PathBuf {
    let path = target(name);
    edit.save_copy(&path, true, &[]).unwrap();
    path
}

fn reopen(path: &Path) -> EditSession {
    EditSession::new(Deck::open(path, &OpenOptions::default(), &NoProgress).unwrap())
}

fn text(parts: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(parts[name].clone()).unwrap()
}

#[test]
fn ink_strokes_are_read_where_they_stand() {
    // The second trace uses single differences for its second point and a
    // second difference for its third, which InkML 3.2.1 reads as
    // (0, 2000), (1000, 2000), (3000, 2000): the speed grows by 1000.
    let builder = with_ink(
        inkml(
            &pen("#E71224"),
            "",
            &["0 0,10000 0", "0 2000,'1000'0,\"1000\"0"],
        ),
        (AT, AT, 10_001 * UNIT, 2_001 * UNIT),
    );
    let edit = session(&builder);
    let objects = ink(&edit);
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0].shape, 5);
    near(&places(&objects[0], 0), &[at(0, 0), at(10_000, 0)]);
    near(
        &places(&objects[0], 1),
        &[at(0, 2000), at(1000, 2000), at(3000, 2000)],
    );
    let one = &objects[0].strokes[0];
    assert_eq!(one.colour, "E71224");
    assert!(!one.highlighter);
    // 0.1 cm is 72/2.54 pt over ten.
    assert!((one.width - 2.834_645_7).abs() < 1e-6, "{}", one.width);
}

#[test]
fn a_highlighter_and_pressure_are_read() {
    let brush = pen("#FFFC00") + &property("rasterOp", "maskPen") + &property("tip", "rectangle");
    let force = "<inkml:channel name=\"F\" type=\"integer\" max=\"32767\" units=\"dev\"/>";
    let builder = with_ink(
        inkml(&brush, force, &["0 0 0,1000 0 32767"]),
        (AT, AT, 1001 * UNIT, UNIT),
    );
    let edit = session(&builder);
    let found = &ink(&edit)[0].strokes[0];
    assert!(found.highlighter);
    assert_eq!(found.colour, "FFFC00");
    let pressures: Vec<Option<f64>> = found.points.iter().map(|p| p.pressure).collect();
    assert_eq!(pressures, [Some(0.0), Some(1.0)]);
}

#[test]
fn ink_is_drawn_from_its_strokes() {
    let builder = with_ink(
        inkml(&pen("#E71224"), "", &["0 0,10000 0"]),
        (AT, AT, 10_001 * UNIT, UNIT),
    );
    let mut deck = builder.open();
    let drawing = deck.layers(SLIDE).unwrap();
    let layer = drawing.layers.iter().find(|l| l.shape == 5).unwrap();
    assert_eq!(layer.kind, Kind::Ink);
    assert_eq!(layer.name, "Ink 5");
    // The strokes reach half their width past the frame, each way.
    let half = 2.834_645_7 / 2.0;
    let (left, right) = (100.0, 100.0 + 10_000.0 * 360.0 / 12700.0);
    let bounds = layer.scene.bounds;
    assert!((bounds.x - (left - half)).abs() < 0.1, "{bounds:?}");
    assert!(
        (bounds.x + bounds.width - (right + half)).abs() < 0.1,
        "{bounds:?}"
    );
    assert!((bounds.height - 2.0 * half).abs() < 0.1, "{bounds:?}");
    assert!(deck.problems().is_empty(), "{:?}", deck.problems());
}

#[test]
fn a_stroke_added_is_kept_as_ink() {
    let mut edit = session(&Builder::new(vec![Slide::with("")]));
    let changed = apply(&mut edit, stroke(&[(50.0, 60.0), (150.0, 80.0)]));
    assert_eq!(changed.shapes.len(), 1);
    let id = changed.shapes[0];
    let path = saved(&mut edit, "added.pptx");
    let again = reopen(&path);
    let objects = ink(&again);
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0].shape, id);
    near(&places(&objects[0], 0), &[(50.0, 60.0), (150.0, 80.0)]);
    assert!((objects[0].strokes[0].width - 4.0).abs() < 0.05);

    let written = parts(&path);
    let slide = text(&written, "ppt/slides/slide1.xml");
    assert!(slide.contains("Requires=\"p14\""), "{slide}");
    assert!(slide.contains("contentPart"), "{slide}");
    assert!(!slide.contains("r:embed=\"\""), "{slide}");
    let types = text(&written, "[Content_Types].xml");
    assert!(types.contains("application/inkml+xml"), "{types}");
    let rels = text(&written, "ppt/slides/_rels/slide1.xml.rels");
    assert!(rels.contains(&format!("{R}/customXml")), "{rels}");
    let traces: Vec<&String> = written
        .keys()
        .filter(|k| k.starts_with("ppt/ink/"))
        .collect();
    assert_eq!(traces.len(), 1);
    // The picture for other programs shows the stroke in its colour.
    let pictures: Vec<&Vec<u8>> = written
        .iter()
        .filter(|(k, _)| k.starts_with("ppt/media/"))
        .map(|(_, v)| v)
        .collect();
    assert_eq!(pictures.len(), 1);
    let picture = image::load_from_memory(pictures[0]).unwrap().to_rgba8();
    assert!(picture
        .pixels()
        .any(|p| p[3] == 255 && p[0] == 0xE7 && p[1] == 0x12 && p[2] == 0x24));
}

#[test]
fn erasing_part_of_a_stroke_splits_it() {
    let mut edit = session(&Builder::new(vec![Slide::with("")]));
    let id = apply(&mut edit, stroke(&[(0.0, 200.0), (200.0, 200.0)])).shapes[0];
    apply(
        &mut edit,
        ObjectOp::EraseStroke {
            path: vec![(100.0, 200.0)],
            radius: 10.0,
            whole: false,
        },
    );
    let objects = ink(&edit);
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0].shape, id);
    assert_eq!(objects[0].strokes.len(), 2);
    near(&places(&objects[0], 0), &[(0.0, 200.0), (90.0, 200.0)]);
    near(&places(&objects[0], 1), &[(110.0, 200.0), (200.0, 200.0)]);
    edit.undo().unwrap();
    near(&places(&ink(&edit)[0], 0), &[(0.0, 200.0), (200.0, 200.0)]);
    edit.redo().unwrap();
    assert_eq!(ink(&edit)[0].strokes.len(), 2);
}

#[test]
fn erasing_a_whole_stroke_takes_the_object() {
    let builder = with_ink(
        inkml(&pen("#E71224"), "", &["0 0,10000 0"]),
        (AT, AT, 10_001 * UNIT, UNIT),
    );
    let mut edit = session(&builder);
    // Away from the stroke nothing changes.
    let miss = apply(
        &mut edit,
        ObjectOp::EraseStroke {
            path: vec![(400.0, 400.0)],
            radius: 5.0,
            whole: true,
        },
    );
    assert!(miss.layers.is_empty() && !edit.is_modified());
    apply(
        &mut edit,
        ObjectOp::EraseStroke {
            path: vec![(120.0, 80.0), (120.0, 120.0)],
            radius: 2.0,
            whole: true,
        },
    );
    assert!(ink(&edit).is_empty());
    let written = parts(&saved(&mut edit, "gone.pptx"));
    assert!(!written.contains_key(INK_PART));
    assert!(!written.contains_key("ppt/media/image1.png"));
}

#[test]
fn a_moved_ink_object_takes_its_picture_along() {
    let builder = with_ink(
        inkml(&pen("#E71224"), "", &["0 0,10000 0"]),
        (AT, AT, 10_001 * UNIT, UNIT),
    );
    let mut edit = session(&builder);
    apply(
        &mut edit,
        ObjectOp::Move {
            shapes: vec![5],
            by: (10.0, 20.0),
        },
    );
    let start = places(&ink(&edit)[0], 0)[0];
    near(&[start], &[(110.0, 120.0)]);
    let written = parts(&saved(&mut edit, "moved.pptx"));
    let slide = text(&written, "ppt/slides/slide1.xml");
    let fallback = &slide[slide.find("Fallback").unwrap()..];
    let moved = format!("x=\"{}\" y=\"{}\"", AT + 127_000, AT + 254_000);
    assert!(fallback.contains(&moved), "{fallback}");
    // It shows what it showed: the picture is kept.
    assert_eq!(written["ppt/media/image1.png"], b"old picture");
}

#[test]
fn a_resized_ink_object_gets_a_new_picture() {
    let builder = with_ink(
        inkml(&pen("#E71224"), "", &["0 0,10000 0"]),
        (AT, AT, 10_001 * UNIT, UNIT),
    );
    let mut edit = session(&builder);
    apply(
        &mut edit,
        ObjectOp::Resize {
            shape: 5,
            to: Rect {
                x: 100.0,
                y: 100.0,
                width: 100.0,
                height: 1.0,
            },
        },
    );
    let ends = places(&ink(&edit)[0], 0);
    // A frame 100 pt wide holds 10001 units, so 10000 of them end at 99.99.
    near(&ends, &[(100.0, 100.0), (199.99, 100.0)]);
    let written = parts(&saved(&mut edit, "resized.pptx"));
    assert!(!written.values().any(|v| v == b"old picture"));
    let pictures = written
        .keys()
        .filter(|k| k.starts_with("ppt/media/"))
        .count();
    assert_eq!(pictures, 1);
}

#[test]
fn ink_of_an_unchanged_slide_is_kept_byte_for_byte() {
    let builder = with_ink(
        inkml(&pen("#E71224"), "", &["0 0,10000 0"]),
        (AT, AT, 10_001 * UNIT, UNIT),
    );
    let mut edit = session(&builder);
    let original = parts(&builder.file());
    edit.apply(Op::Slides(SlideOp::Add {
        at: 1,
        layout: edit.deck().layouts().unwrap()[0].id.clone(),
    }))
    .unwrap();
    let written = parts(&saved(&mut edit, "untouched.pptx"));
    for name in ["ppt/slides/slide1.xml", INK_PART, "ppt/media/image1.png"] {
        assert_eq!(written[name], original[name], "{name}");
    }
}

#[test]
fn erasing_on_a_copied_slide_leaves_the_other() {
    let builder = with_ink(
        inkml(&pen("#E71224"), "", &["0 0,10000 0"]),
        (AT, AT, 10_001 * UNIT, UNIT),
    );
    let mut edit = session(&builder);
    edit.apply(Op::Slides(SlideOp::Duplicate {
        slides: vec![SLIDE],
    }))
    .unwrap();
    let copy = edit.deck().slides().nth(1).unwrap().id;
    apply(
        &mut edit,
        ObjectOp::EraseStroke {
            path: vec![(200.0, 100.0)],
            radius: 5.0,
            whole: false,
        },
    );
    assert_eq!(ink(&edit)[0].strokes.len(), 2);
    assert_eq!(edit.deck().ink(copy).unwrap()[0].strokes.len(), 1);
}

#[test]
fn undoing_ink_leaves_the_deck_as_read() {
    let builder = with_ink(
        inkml(&pen("#E71224"), "", &["0 0,10000 0"]),
        (AT, AT, 10_001 * UNIT, UNIT),
    );
    let mut edit = session(&builder);
    let original = parts(&builder.file());
    apply(&mut edit, stroke(&[(10.0, 10.0), (20.0, 30.0)]));
    apply(
        &mut edit,
        ObjectOp::EraseStroke {
            path: vec![(200.0, 100.0)],
            radius: 5.0,
            whole: false,
        },
    );
    apply(
        &mut edit,
        ObjectOp::Move {
            shapes: vec![5],
            by: (1.0, 1.0),
        },
    );
    while edit.undo().is_some() {}
    let written = parts(&saved(&mut edit, "undone.pptx"));
    for (name, data) in &original {
        assert_eq!(&written[name], data, "{name}");
    }
}

#[test]
fn ink_is_copied_and_pasted_with_its_strokes() {
    let builder = with_ink(
        inkml(&pen("#E71224"), "", &["0 0,10000 0"]),
        (AT, AT, 10_001 * UNIT, UNIT),
    );
    let mut edit = session(&builder);
    let data = edit.copy(SLIDE, &[5]).unwrap();
    let changed = apply(
        &mut edit,
        ObjectOp::Paste {
            data: data.into(),
            by: Some((0.0, 50.0)),
        },
    );
    let id = changed.shapes[0];
    assert_ne!(id, 5);
    let objects = ink(&edit);
    assert_eq!(objects.len(), 2);
    assert_eq!(objects[1].shape, id);
    near(&places(&objects[1], 0)[..1], &[(100.0, 150.0)]);
    let written = parts(&saved(&mut edit, "pasted.pptx"));
    let slide = text(&written, "ppt/slides/slide1.xml");
    // The object and its picture for other programs share an id.
    let named = format!("cNvPr id=\"{id}\"");
    assert_eq!(slide.matches(&named).count(), 2, "{slide}");
}

#[test]
fn ink_is_scaled_with_the_slides() {
    let builder = with_ink(
        inkml(&pen("#E71224"), "", &["0 0,10000 0"]),
        (AT, AT, 10_001 * UNIT, UNIT),
    );
    let mut edit = session(&builder);
    // 720 by 540 pt at half its size.
    edit.apply(Op::Slides(SlideOp::SetSize {
        width: 360.0,
        height: 270.0,
        scale: true,
    }))
    .unwrap();
    near(&places(&ink(&edit)[0], 0)[..1], &[(50.0, 50.0)]);
    let written = parts(&saved(&mut edit, "scaled.pptx"));
    let slide = text(&written, "ppt/slides/slide1.xml");
    let fallback = &slide[slide.find("Fallback").unwrap()..];
    assert!(fallback.contains("x=\"635000\" y=\"635000\""), "{fallback}");
}

#[test]
fn force_sets_the_width_of_a_pen() {
    // As measured from PowerPoint: the brush's width at half force, and 0.15
    // of it with none.
    let force = "<inkml:channel name=\"F\" type=\"integer\" max=\"32767\" units=\"dev\"/>";
    let width = 2.834_645_7;
    for (value, share) in [("16384", 1.0), ("0", 0.15), ("32767", 1.85)] {
        let trace = format!("0 0 {value},10000 0 {value}");
        let builder = with_ink(
            inkml(&pen("#E71224"), force, &[&trace]),
            (AT, AT, 10_001 * UNIT, UNIT),
        );
        let mut deck = builder.open();
        let drawing = deck.layers(SLIDE).unwrap();
        let layer = drawing.layers.iter().find(|l| l.shape == 5).unwrap();
        let height = layer.scene.bounds.height;
        assert!((height - width * share).abs() < 0.05, "{value}: {height}");
    }
}
