// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! 3-D models on slides ([MS-ODRAWXML] 2.31): drawn, put in, turned and kept
//! in step with their stored pictures.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{Builder, Slide};
use kernkraft_pptx::{
    Deck, EditSession, Kind, ModelLook, ObjectOp, Op, SlideId, SlideOp, TimingOp, TransitionChange,
};
use kernkraft_scene::{Rect, Step};

const SLIDE: SlideId = SlideId(256);
const MODEL_RELATIONSHIP: &str =
    "http://schemas.microsoft.com/office/2017/06/relationships/model3d";

/// A GLB of a box from (-1, -1, -1) to (1, 1, 0.5), a face of each colour,
/// written by hand from the glTF 2.0 specification.
fn box_model() -> Vec<u8> {
    let corner = |i: usize| {
        [
            if i & 1 == 0 { -1.0_f32 } else { 1.0 },
            if i & 2 == 0 { -1.0 } else { 1.0 },
            if i & 4 == 0 { -1.0 } else { 0.5 },
        ]
    };
    let mut bin: Vec<u8> = (0..8).flat_map(corner).flat_map(f32::to_le_bytes).collect();
    // Anticlockwise from outside: front, back, right, left, top, bottom.
    for quad in [
        [4_u8, 5, 7, 6],
        [1, 0, 2, 3],
        [5, 1, 3, 7],
        [0, 4, 6, 2],
        [6, 7, 3, 2],
        [0, 1, 5, 4],
    ] {
        bin.extend([quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]]);
    }
    let asset = r#"{"asset":{"version":"2.0"},"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],
        "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0.8,0.1,0.1,1],"metallicFactor":0}}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3"},
                     {"bufferView":1,"componentType":5121,"count":36,"type":"SCALAR"}],
        "bufferViews":[{"buffer":0,"byteLength":96},{"buffer":0,"byteOffset":96,"byteLength":36}],
        "buffers":[{"byteLength":132}]}"#;
    let mut json = asset.as_bytes().to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut out = b"glTF".to_vec();
    out.extend(2_u32.to_le_bytes());
    out.extend(((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

fn session() -> EditSession {
    EditSession::new(Builder::new(vec![Slide::with("")]).open())
}

fn apply(s: &mut EditSession, op: ObjectOp) -> Vec<u32> {
    s.apply(Op::Object { slide: SLIDE, op })
        .expect("the change")
        .shapes
}

fn insert(s: &mut EditSession) -> u32 {
    apply(
        s,
        ObjectOp::InsertModel {
            data: box_model().into(),
            at: Rect {
                x: 100.0,
                y: 100.0,
                width: 300.0,
                height: 300.0,
            },
        },
    )[0]
}

/// The model's layer: its box and the picture in it.
fn layer(deck: &mut Deck) -> (Rect, Vec<u8>, u32, u32) {
    let drawing = deck.layers(SLIDE).unwrap();
    let layer = drawing
        .layers
        .iter()
        .find(|l| l.kind == Kind::Model)
        .expect("a model layer");
    let Some(Step::Image { image, .. }) = layer.scene.steps.first() else {
        panic!("no picture: {:?}", layer.scene.steps.len());
    };
    (layer.rect, image.rgba.clone(), image.width, image.height)
}

fn middle(rect: Rect) -> (f64, f64) {
    (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

/// The slide's XML as a save writes it, and the bytes of the picture its
/// model names.
fn stored(s: &mut EditSession) -> (String, Vec<u8>) {
    let path = Builder::new(Vec::new()).file().with_extension("saved.pptx");
    s.save_copy(&path, true, &[]).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let text = |archive: &mut zip::ZipArchive<std::fs::File>, name: &str| {
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut archive.by_name(name).unwrap(), &mut out).unwrap();
        out
    };
    let slide = String::from_utf8(text(&mut archive, "ppt/slides/slide1.xml")).unwrap();
    let rels = String::from_utf8(text(&mut archive, "ppt/slides/_rels/slide1.xml.rels")).unwrap();
    // Both the stored picture and what stands for it name one relationship.
    let ids: Vec<&str> = slide
        .split("blip r:embed=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert_eq!(ids.len(), 2, "{slide}");
    assert_eq!(ids[0], ids[1]);
    let target = rels
        .split("<Relationship ")
        .find(|r| r.contains(&format!("Id=\"{}\"", ids[0])))
        .and_then(|r| r.split("Target=\"../").nth(1))
        .and_then(|r| r.split('"').next())
        .unwrap();
    let picture = text(&mut archive, &format!("ppt/{target}"));
    assert!(rels.contains(MODEL_RELATIONSHIP));
    (slide, picture)
}

#[test]
fn an_inserted_model_fits_its_box_and_is_set_up_as_powerpoint_does() {
    let mut s = session();
    let shape = insert(&mut s);
    let (rect, rgba, width, height) = layer(s.deck_mut());
    // The box is wider than deep on screen, so it fills the width.
    assert!((rect.width - 300.0).abs() < 0.1, "{rect:?}");
    assert!(rect.height <= 300.1);
    let (x, y) = middle(rect);
    assert!((x - 250.0).abs() < 0.1 && (y - 250.0).abs() < 0.1);
    let centre = ((height / 2 * width + width / 2) * 4) as usize;
    assert_eq!(rgba[centre + 3], 255);
    let (slide, picture) = stored(&mut s);
    // Two units across make half a metre to the unit; the box is 1.5 units
    // deep, its middle 0.25 units behind the origin: 4 500 000 EMU forward.
    assert!(slide.contains("<am3d:meterPerModelUnit n=\"500000\" d=\"1000000\"/>"));
    assert!(
        slide.contains("<am3d:preTrans dx=\"0\" dy=\"0\" dz=\"4500000\"/>"),
        "{slide}"
    );
    assert!(slide.contains("Requires=\"am3d\""));
    assert_eq!(&picture[1..4], b"PNG");
    // It moves and goes with everything that stands for it.
    apply(
        &mut s,
        ObjectOp::Move {
            shapes: vec![shape],
            by: (50.0, 0.0),
        },
    );
    assert!((middle(layer(s.deck_mut()).0).0 - 300.0).abs() < 0.1);
}

#[test]
fn the_stored_picture_changes_with_the_view() {
    let mut s = session();
    let shape = insert(&mut s);
    let (before_rect, before_pixels, ..) = layer(s.deck_mut());
    let (_, before_picture) = stored(&mut s);
    apply(
        &mut s,
        ObjectOp::SetView {
            shape,
            turns: [0.0, 45.0, 0.0],
        },
    );
    let (rect, pixels, ..) = layer(s.deck_mut());
    assert!(pixels != before_pixels);
    assert!(rect.width > before_rect.width, "{rect:?}");
    // The frame grows about its middle.
    let (a, b) = (middle(rect), middle(before_rect));
    assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
    let (slide, picture) = stored(&mut s);
    assert!(slide.contains("ay=\"2700000\""), "{slide}");
    assert!(picture != before_picture);
    // One step of undo brings the view back.
    s.undo().unwrap();
    let (back, pixels, ..) = layer(s.deck_mut());
    assert!(pixels == before_pixels);
    assert!((back.width - before_rect.width).abs() < 0.01);
}

#[test]
fn a_drag_turns_about_the_screens_axes() {
    let mut s = session();
    let shape = insert(&mut s);
    for _ in 0..2 {
        apply(
            &mut s,
            ObjectOp::RotateModel {
                shape,
                about_up: 45.0,
                about_right: 0.0,
            },
        );
    }
    assert!(stored(&mut s).0.contains("ay=\"5400000\""));
    // Now a drag up and down turns about the screen's x.
    apply(
        &mut s,
        ObjectOp::RotateModel {
            shape,
            about_up: 0.0,
            about_right: 90.0,
        },
    );
    let slide = stored(&mut s).0;
    // Rx(90) after Ry(90) is Rx(90) followed by Rz(90).
    let turns = slide
        .split("<am3d:rot ")
        .nth(1)
        .and_then(|r| r.split("/>").next());
    assert_eq!(turns, Some("ax=\"5400000\" az=\"5400000\""));
}

#[test]
fn a_resized_model_scales_its_viewport() {
    let mut s = session();
    let shape = insert(&mut s);
    let rect = layer(s.deck_mut()).0;
    let viewport = |s: &mut EditSession| -> f64 {
        let slide = stored(s).0;
        slide
            .split("viewportSz=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .and_then(|v| v.parse().ok())
            .unwrap()
    };
    let before = viewport(&mut s);
    apply(
        &mut s,
        ObjectOp::Resize {
            shape,
            to: Rect {
                width: rect.width / 2.0,
                height: rect.height / 2.0,
                ..rect
            },
        },
    );
    assert!((viewport(&mut s) - before / 2.0).abs() <= 1.0);
}

#[test]
fn a_model_that_cannot_be_read_shows_its_stored_picture() {
    let mut s = session();
    let shape = insert(&mut s);
    let path = Builder::new(Vec::new())
        .file()
        .with_extension("broken.pptx");
    s.save_copy(&path, true, &[]).unwrap();
    // The same deck with the model's bytes spoilt.
    let mut from = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let out = path.with_extension("spoilt.pptx");
    let mut to = zip::ZipWriter::new(std::fs::File::create(&out).unwrap());
    for i in 0..from.len() {
        let mut entry = from.by_index(i).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
        if name.ends_with(".glb") {
            bytes = b"not a model".to_vec();
        }
        to.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut to, &bytes).unwrap();
    }
    to.finish().unwrap();
    let mut deck = Deck::open(&out, &Default::default(), &kernkraft_fs::NoProgress).unwrap();
    let (_, rgba, ..) = layer(&mut deck);
    assert!(!rgba.is_empty());
    assert!(
        deck.problems()
            .iter()
            .any(|p| format!("{p:?}").contains("stored picture")),
        "{:?}",
        deck.problems()
    );
    let _ = shape;
}

#[test]
fn morph_turns_a_model_from_one_view_to_the_other() {
    let mut s = session();
    let shape = insert(&mut s);
    let next = s
        .apply(Op::Slides(SlideOp::Duplicate {
            slides: vec![SLIDE],
        }))
        .unwrap()
        .slides[0];
    s.apply(Op::Object {
        slide: next,
        op: ObjectOp::SetView {
            shape,
            turns: [0.0, 90.0, 0.0],
        },
    })
    .unwrap();
    let change = TransitionChange {
        kind: Some("morph".to_owned()),
        duration: Some(2000.0),
        ..TransitionChange::default()
    };
    s.apply(Op::Timing {
        slide: next,
        op: TimingOp::SetTransition { change },
    })
    .unwrap();
    let width = |deck: &mut Deck, id| {
        let drawing = deck.layers(id).unwrap();
        let found = drawing.layers.iter().find(|l| l.kind == Kind::Model);
        found.unwrap().rect.width
    };
    let (first, last) = (width(s.deck_mut(), SLIDE), width(s.deck_mut(), next));
    let morph = s.deck_mut().morph(SLIDE, next).unwrap();
    let halfway = morph.at(1000.0).unwrap();
    let models: Vec<_> = halfway.layers.iter().filter(|l| l.shape == shape).collect();
    // One picture of it, solid, seen from between: a box shows its corner
    // there, wider than either of the faces it starts and ends on.
    assert_eq!(models.len(), 1);
    assert!((models[0].opacity - 1.0).abs() < 1e-9);
    assert!(
        models[0].rect.width > first.max(last),
        "{:?}",
        models[0].rect
    );
    // The same view asked for on its own has the same frame.
    let look = ModelLook {
        turns: Some([0.0, 45.0, 0.0]),
        moving: true,
        ..ModelLook::default()
    };
    let shot = s.deck_mut().model_picture(SLIDE, shape, look).unwrap();
    assert!(
        (shot.size.0 - models[0].rect.width).abs() < 0.5,
        "{:?}",
        shot.size
    );
    assert!((shot.turns[1] - 45.0).abs() < 1e-9);
}

#[test]
fn a_dragged_view_is_drawn_without_changing_the_slide() {
    let mut s = session();
    let shape = insert(&mut s);
    let info = s.deck_mut().model_info(SLIDE, shape).unwrap();
    assert_eq!(info.turns, [0.0; 3]);
    assert!(info.animations.is_empty());
    let (before, ..) = layer(s.deck_mut());
    let look = ModelLook {
        drag: (30.0, 0.0),
        moving: true,
        ..ModelLook::default()
    };
    let shot = s.deck_mut().model_picture(SLIDE, shape, look).unwrap();
    assert!((shot.turns[1] - 30.0).abs() < 1e-9);
    // Drawn small while it moves.
    assert!(f64::from(shot.bitmap.width) <= shot.size.0 * 1.5 + 1.0);
    assert_eq!(layer(s.deck_mut()).0, before);
}
