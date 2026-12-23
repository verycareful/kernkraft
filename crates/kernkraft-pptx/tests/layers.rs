// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_pptx::{Kind, OpenOptions, Origin, SlideDrawing, SlideId};
use kernkraft_scene::{Bitmap, Rect, Step};

const FIRST: SlideId = SlideId(256);

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn red(id: u32, ph: &str, x: i64, y: i64, cx: i64, cy: i64) -> String {
    shape(id, ph, &format!("{}{RED}", xfrm(x, y, cx, cy)), "")
}

fn png(shade: u8) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(64, 64, image::Rgba([shade, 0, 0, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn picture(id: u32, relationship: &str) -> String {
    format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\" descr=\"A square\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>\
         <p:blipFill><a:blip r:embed=\"{relationship}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
         <p:spPr>{}</p:spPr></p:pic>",
        xfrm(10, 10, 64, 64)
    )
}

fn related(slide: &mut Slide, id: &str, kind: &str, target: &str) {
    slide
        .rels
        .push((id.to_owned(), kind.to_owned(), target.to_owned()));
}

fn images(steps: &[Step], found: &mut Vec<Arc<Bitmap>>) {
    for step in steps {
        match step {
            Step::Image { image, .. } => found.push(image.clone()),
            Step::Group { steps, .. } => images(steps, found),
            _ => {}
        }
    }
}

fn lines(drawing: &SlideDrawing) -> Vec<String> {
    drawing
        .texts
        .iter()
        .flat_map(|t| t.lines.iter().map(|l| l.text.clone()))
        .collect()
}

#[test]
fn placeholder_takes_place_from_layout_then_master() {
    let title = shape(2, "<p:ph type=\"title\"/>", "", "Title");
    let body = shape(3, "<p:ph idx=\"1\"/>", "", "Body");
    let mut builder = Builder::new(vec![Slide::with(&format!("{title}{body}"))]);
    builder.layout = format!(
        "{}{}",
        red(2, "<p:ph type=\"title\"/>", 10, 20, 300, 100),
        shape(3, "<p:ph idx=\"1\"/>", "", "")
    );
    builder.master = format!(
        "{}{}",
        red(2, "<p:ph type=\"title\"/>", 1, 1, 1, 1),
        red(3, "<p:ph type=\"body\" idx=\"1\"/>", 30, 200, 400, 250)
    );
    builder.master_text_styles =
        "<p:titleStyle><a:lvl1pPr><a:defRPr sz=\"4000\"/></a:lvl1pPr></p:titleStyle>\
         <p:bodyStyle><a:lvl1pPr><a:defRPr sz=\"2000\"/></a:lvl1pPr></p:bodyStyle>"
            .to_owned();
    let mut deck = builder.open();
    let drawing = deck.layers(FIRST).unwrap();
    let places: Vec<Rect> = drawing.layers[1..].iter().map(|l| l.rect).collect();
    assert_eq!(
        places,
        [
            rect(10.0, 20.0, 300.0, 100.0),
            rect(30.0, 200.0, 400.0, 250.0)
        ]
    );
    // A single line is 1.2 times its size.
    let heights: Vec<f64> = drawing
        .texts
        .iter()
        .map(|t| t.lines[0].rect.height)
        .collect();
    assert!((heights[0] - 48.0).abs() < 0.01, "{heights:?}");
    assert!((heights[1] - 24.0).abs() < 0.01, "{heights:?}");
    assert!(deck.problems().is_empty(), "{:?}", deck.problems());
}

#[test]
fn layers_go_from_the_background_through_master_and_layout_to_the_slide() {
    let mut without = Slide::with(&red(2, "", 0, 0, 10, 10));
    without.attributes = "showMasterSp=\"0\"".to_owned();
    let mut builder = Builder::new(vec![Slide::with(&red(2, "", 0, 0, 10, 10)), without]);
    builder.master = format!(
        "{}{}",
        red(7, "", 1, 1, 5, 5),
        red(8, "<p:ph type=\"title\"/>", 1, 1, 5, 5)
    );
    builder.layout = red(9, "", 2, 2, 5, 5);
    let mut deck = builder.open();
    let drawn: Vec<(Origin, u32)> = deck
        .layers(FIRST)
        .unwrap()
        .layers
        .iter()
        .map(|l| (l.origin, l.shape))
        .collect();
    assert_eq!(
        drawn,
        [
            (Origin::Background, 0),
            (Origin::Master, 7),
            (Origin::Layout, 9),
            (Origin::Slide, 2)
        ]
    );
    let second = deck.layers(SlideId(257)).unwrap();
    assert_eq!(second.layers.len(), 2);
    assert_eq!(second.layers[1].origin, Origin::Slide);
}

#[test]
fn a_group_is_one_layer_with_its_shapes_where_it_puts_them() {
    let group = format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"4\" name=\"Group\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
         <p:grpSpPr><a:xfrm><a:off x=\"1270000\" y=\"1270000\"/><a:ext cx=\"2540000\" cy=\"2540000\"/>\
         <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"1270000\" cy=\"1270000\"/></a:xfrm></p:grpSpPr>{}</p:grpSp>",
        red(5, "", 10, 10, 20, 20)
    );
    let mut deck = Builder::new(vec![Slide::with(&group)]).open();
    let drawing = deck.layers(FIRST).unwrap();
    assert_eq!(drawing.layers.len(), 2);
    let layer = &drawing.layers[1];
    assert_eq!(layer.kind, Kind::Group);
    assert_eq!(layer.rect, rect(100.0, 100.0, 200.0, 200.0));
    // The child at 10 of 100 units, in a group drawn at twice the size.
    let bounds = layer.scene.bounds;
    assert!(
        (bounds.x - 120.0).abs() < 1.0 && (bounds.width - 40.0).abs() < 2.0,
        "{bounds:?}"
    );
}

#[test]
fn a_slide_with_a_broken_part_shows_the_rest_and_says_so() {
    let mut slide = Slide::with(&format!(
        "{}{}",
        picture(2, "rId5"),
        red(3, "", 100, 100, 10, 10)
    ));
    related(&mut slide, "rId5", "image", "../media/image1.png");
    let mut builder = Builder::new(vec![slide]);
    builder
        .parts
        .push(("ppt/media/image1.png".to_owned(), b"not a picture".to_vec()));
    let mut deck = builder.open();
    let drawing = deck.layers(FIRST).unwrap();
    assert_eq!(drawing.layers.len(), 3);
    assert_eq!(drawing.layers[1].kind, Kind::Other);
    assert_eq!(drawing.layers[2].kind, Kind::Shape);
    let said: Vec<&str> = deck.problems().iter().map(|p| p.what.as_str()).collect();
    assert!(
        said.iter().any(|w| w.contains("/ppt/media/image1.png")),
        "{said:?}"
    );
    assert_eq!(deck.problems()[0].slide, Some(FIRST));
}

#[test]
fn a_picture_is_a_layer_and_is_decoded_once() {
    let slides: Vec<Slide> = (0..2)
        .map(|_| {
            let mut slide = Slide::with(&picture(2, "rId5"));
            related(&mut slide, "rId5", "image", "../media/image1.png");
            slide
        })
        .collect();
    let mut builder = Builder::new(slides);
    builder
        .parts
        .push(("ppt/media/image1.png".to_owned(), png(200)));
    let mut deck = builder.open();
    let first = deck.layers(FIRST).unwrap();
    let second = deck.layers(SlideId(257)).unwrap();
    assert_eq!(first.layers[1].kind, Kind::Picture);
    assert_eq!(first.layers[1].alt, "A square");
    let (mut a, mut b) = (Vec::new(), Vec::new());
    images(&first.layers[1].scene.steps, &mut a);
    images(&second.layers[1].scene.steps, &mut b);
    assert!(Arc::ptr_eq(&a[0], &b[0]));
}

#[test]
fn memory_stays_bounded_over_250_slides() {
    let slides: Vec<Slide> = (1..=250)
        .map(|n| {
            let mut slide = Slide::with(&picture(2, "rId5"));
            related(
                &mut slide,
                "rId5",
                "image",
                &format!("../media/image{n}.png"),
            );
            slide
        })
        .collect();
    let mut builder = Builder::new(slides);
    for n in 1..=250u32 {
        builder
            .parts
            .push((format!("ppt/media/image{n}.png"), png((n % 251) as u8)));
    }
    // Each decoded picture is 16 KiB: room for a handful of slides.
    let budget = 100 << 10;
    let mut deck = builder.open_with(&OpenOptions {
        memory: budget,
        ..OpenOptions::default()
    });
    let mut first = Vec::new();
    images(
        &deck.layers(FIRST).unwrap().layers[1].scene.steps,
        &mut first,
    );
    let watched = Arc::downgrade(&first[0]);
    drop(first);
    for n in 0..250 {
        deck.layers(SlideId(256 + n)).unwrap();
        assert!(deck.held() <= budget, "{} after {n}", deck.held());
    }
    assert!(deck.held() > 16 << 10);
    assert!(
        watched.upgrade().is_none(),
        "the first picture is still held"
    );
}

#[test]
fn table_cells_and_fields_give_their_lines() {
    let table = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"3\" name=\"Table\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>\
        <p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"635000\"/></p:xfrm>\
        <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblGrid><a:gridCol w=\"1270000\"/></a:tblGrid>\
        <a:tr h=\"635000\"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>Cell</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>";
    let number = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"4\" name=\"Number\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}</p:spPr>\
         <p:txBody><a:bodyPr/><a:p><a:fld id=\"{{0}}\" type=\"slidenum\"><a:t>99</a:t></a:fld></a:p></p:txBody></p:sp>",
        xfrm(0, 100, 100, 40)
    );
    let mut deck = Builder::new(vec![Slide::with(&format!("{table}{number}"))]).open();
    let drawing = deck.layers(FIRST).unwrap();
    assert_eq!(drawing.layers[1].kind, Kind::Table);
    assert_eq!(drawing.texts[0].cell, Some((0, 0)));
    assert_eq!(lines(&drawing), ["Cell", "1"]);
}

#[test]
fn a_fill_overlay_is_laid_over_the_fill() {
    let properties = format!(
        "{}{RED}<a:effectLst><a:fillOverlay blend=\"mult\"><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></a:fillOverlay></a:effectLst>",
        xfrm(0, 0, 10, 10)
    );
    let mut deck = Builder::new(vec![Slide::with(&shape(2, "", &properties, ""))]).open();
    let drawing = deck.layers(FIRST).unwrap();
    let [Step::Group { steps, .. }] = drawing.layers[1].scene.steps.as_slice() else {
        panic!("not one group");
    };
    assert!(matches!(steps[0], Step::Fill { .. }));
    assert!(matches!(
        steps[1],
        Step::Group {
            blend: kernkraft_scene::BlendMode::Multiply,
            ..
        }
    ));
}

#[test]
fn effects_not_drawn_are_said() {
    let properties = format!("{}{RED}<a:sp3d><a:bevelT/></a:sp3d>", xfrm(0, 0, 10, 10));
    let glowing = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Glow\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}</p:spPr>\
         <p:txBody><a:bodyPr/><a:p><a:r><a:rPr><a:effectLst><a:glow rad=\"12700\"><a:srgbClr val=\"00FF00\"/></a:glow></a:effectLst></a:rPr><a:t>x</a:t></a:r></a:p></p:txBody></p:sp>",
        xfrm(0, 0, 50, 50)
    );
    let shapes = format!("{}{glowing}", shape(2, "", &properties, ""));
    let mut deck = Builder::new(vec![Slide::with(&shapes)]).open();
    deck.layers(FIRST).unwrap();
    let said: Vec<&str> = deck.problems().iter().map(|p| p.what.as_str()).collect();
    assert_eq!(
        said,
        ["3-D effects are not drawn", "effects on text are not drawn"]
    );
}

#[test]
fn a_background_fill_not_drawn_is_said() {
    let through = shape(2, "", &xfrm(0, 0, 10, 10), "").replace("<p:sp>", "<p:sp useBgFill=\"1\">");
    let mut deck = Builder::new(vec![Slide::with(&through)]).open();
    deck.layers(FIRST).unwrap();
    assert_eq!(
        deck.problems()[0].what,
        "Shape 2: filled with the background, shown as see-through"
    );
}
