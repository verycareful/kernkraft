// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Shapes turned and given depth under parallel and oblique cameras.

#![allow(clippy::unwrap_used)]

mod common;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_pptx::SlideId;
use kernkraft_scene::{Path, Segment, Step};

const FIRST: SlideId = SlideId(256);

/// A red square of 100 points with `three` after its fill: the paths filled and
/// what was reported.
fn drawn(three: &str) -> (Vec<Path>, Vec<String>) {
    let properties = format!("{}{RED}{three}", xfrm(100, 100, 100, 100));
    let shapes = shape(2, "", &properties, "");
    let mut deck = Builder::new(vec![Slide::with(&shapes)]).open();
    let drawing = deck.layers(FIRST).unwrap();
    fn fills(steps: &[Step], into: &mut Vec<Path>) {
        for step in steps {
            match step {
                Step::Fill { path, .. } => into.push(path.clone()),
                Step::Group { steps, .. } => fills(steps, into),
                _ => {}
            }
        }
    }
    let mut paths = Vec::new();
    fills(&drawing.layers.last().unwrap().scene.steps, &mut paths);
    let said = deck.problems().iter().map(|p| p.what.clone()).collect();
    (paths, said)
}

/// The box round a path, from the square's own corner.
fn extent(path: &Path) -> [f64; 4] {
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for segment in &path.segments {
        if let Segment::MoveTo(p) | Segment::LineTo(p) = segment {
            out = [
                out[0].min(p.0),
                out[1].min(p.1),
                out[2].max(p.0),
                out[3].max(p.1),
            ];
        }
    }
    out
}

fn assert_extent(path: &Path, expected: [f64; 4]) {
    let found = extent(path);
    assert!(
        found
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 0.01),
        "{found:?} against {expected:?}"
    );
}

fn scene(camera: &str) -> String {
    format!("<a:scene3d>{camera}<a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d>")
}

#[test]
fn a_camera_turned_about_the_upright_narrows_the_face() {
    // 60 degrees about the upright: the width halves, about the centre.
    let camera = "<a:camera prst=\"orthographicFront\"><a:rot lat=\"0\" lon=\"3600000\" rev=\"0\"/></a:camera>";
    let (paths, said) = drawn(&scene(camera));
    assert_eq!(said, Vec::<String>::new());
    assert_eq!(paths.len(), 1);
    assert_extent(&paths[0], [125.0, 100.0, 175.0, 200.0]);
}

#[test]
fn an_oblique_camera_shows_the_walls_behind_the_face() {
    // 40 points of depth, shifted left by 0.3 of it.
    let camera = "<a:camera prst=\"obliqueLeft\"/>";
    let (paths, said) = drawn(&format!("{}<a:sp3d extrusionH=\"508000\"/>", scene(camera)));
    assert_eq!(said, Vec::<String>::new());
    // A sheet under the walls, the one wall seen, and the face.
    assert_eq!(paths.len(), 3);
    assert_extent(&paths[1], [88.0, 100.0, 100.0, 200.0]);
    assert_extent(&paths[2], [100.0, 100.0, 200.0, 200.0]);
}

#[test]
fn a_perspective_draws_the_farther_side_smaller() {
    // Turned 20.2 degrees about the upright with a field of view of 45: the eye is 453 / tan(22.5) = 1093.64 points away, the left edge
    // 17.26 points behind the middle and the right as far in front of it.
    let camera = "<a:camera prst=\"perspectiveFront\" fov=\"2700000\"><a:rot lat=\"0\" lon=\"1212000\" rev=\"0\"/></a:camera>";
    let (paths, said) = drawn(&scene(camera));
    assert_eq!(said, Vec::<String>::new());
    assert_extent(&paths[0], [103.805, 99.198, 197.677, 200.802]);
}

#[test]
fn a_legacy_perspective_is_said_and_the_shape_drawn_flat() {
    let (paths, said) = drawn(&scene("<a:camera prst=\"legacyPerspectiveLeft\"/>"));
    assert_eq!(said, ["3-D effects are not drawn"]);
    assert_extent(&paths[0], [100.0, 100.0, 200.0, 200.0]);
}

#[test]
fn a_bevel_lays_bands_round_the_face() {
    // A straight cut 10 points wide and high, seen from the front.
    let three = format!(
        "{}<a:sp3d><a:bevelT w=\"127000\" h=\"127000\" prst=\"angle\"/></a:sp3d>",
        scene("<a:camera prst=\"orthographicFront\"/>")
    );
    let (paths, said) = drawn(&three);
    assert_eq!(said, Vec::<String>::new());
    // The face and one band a side.
    assert_eq!(paths.len(), 5);
    let mut bands: Vec<[f64; 4]> = paths[1..].iter().map(extent).collect();
    bands.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(bands[0], [100.0, 100.0, 110.0, 200.0]);
    assert_eq!(bands[3], [190.0, 100.0, 200.0, 200.0]);
}

#[test]
fn a_picture_is_turned_with_its_box() {
    let picture = format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"2\" name=\"Picture\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>\
         <p:blipFill><a:blip r:embed=\"rId9\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
         <p:spPr>{}<a:scene3d><a:camera prst=\"orthographicFront\"><a:rot lat=\"0\" lon=\"3600000\" rev=\"0\"/></a:camera>\
         <a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d></p:spPr></p:pic>",
        xfrm(100, 100, 100, 100)
    );
    let image = image::RgbaImage::from_pixel(4, 4, image::Rgba([9, 9, 9, 255]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    let mut slide = Slide::with(&picture);
    slide.rels = vec![("rId9".into(), "image".into(), "../media/image1.png".into())];
    let mut builder = Builder::new(vec![slide]);
    builder.parts = vec![("ppt/media/image1.png".into(), bytes.into_inner())];
    let mut deck = builder.open();
    let drawing = deck.layers(FIRST).unwrap();
    fn placed(steps: &[Step]) -> Option<[f64; 2]> {
        steps.iter().find_map(|step| match step {
            Step::Image { placement, .. } => Some([placement.x0, placement.xx]),
            Step::Group { steps, .. } => placed(steps),
            _ => None,
        })
    }
    let [x0, xx] = placed(&drawing.layers.last().unwrap().scene.steps).unwrap();
    assert!(
        (x0 - 125.0).abs() < 0.01 && (xx - 50.0).abs() < 0.01,
        "{x0} {xx}"
    );
    assert!(deck.problems().is_empty(), "{:?}", deck.problems());
}

#[test]
fn the_walls_take_the_outlines_colour() {
    let three = format!(
        "<a:ln><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill></a:ln>{}<a:sp3d extrusionH=\"508000\"/>",
        scene("<a:camera prst=\"obliqueLeft\"/>")
    );
    let properties = format!("{}{RED}{three}", xfrm(100, 100, 100, 100));
    let mut deck = Builder::new(vec![Slide::with(&shape(2, "", &properties, ""))]).open();
    let drawing = deck.layers(FIRST).unwrap();
    fn first_fill(steps: &[Step]) -> Option<[u8; 3]> {
        steps.iter().find_map(|step| match step {
            Step::Fill {
                paint: kernkraft_scene::Paint::Solid(c),
                ..
            } => Some([c.r, c.g, c.b]),
            Step::Group { steps, .. } => first_fill(steps),
            _ => None,
        })
    }
    // The sheet under the walls: black, shaded, with no red in it.
    let [r, g, b] = first_fill(&drawing.layers.last().unwrap().scene.steps).unwrap();
    assert!(r == g && g == b && r < 80, "{r} {g} {b}");
}

#[test]
fn a_see_through_material_is_said_to_be_left_out() {
    let three = format!(
        "{}<a:sp3d extrusionH=\"508000\" prstMaterial=\"clear\"/>",
        scene("<a:camera prst=\"obliqueLeft\"/>")
    );
    assert_eq!(drawn(&three).1, ["3-D effects are not drawn"]);
}
