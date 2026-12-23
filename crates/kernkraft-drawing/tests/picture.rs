// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Pictures: crop, clipping, recolouring, and which alternate content is
//! read.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{element, parse, theme, NAMESPACE};
use kernkraft_drawing::{
    alternate_children, outline, picture_steps, ColourMap, Fill, Frame, Geometry, Palette, Picture,
    Size, Surroundings, Theme,
};
use kernkraft_scene::{Bitmap, Paint, Rect, Rgba, Step};

const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

const BOX: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 200.0,
    height: 100.0,
};

fn blip(effects: &str, rest: &str) -> Fill {
    let doc = element(
        "spPr",
        &format!("xmlns:r=\"{R}\""),
        &format!("<a:blipFill><a:blip r:embed=\"rId1\">{effects}</a:blip>{rest}<a:stretch><a:fillRect/></a:stretch></a:blipFill>"),
    );
    Fill::inside(&doc, doc.root()).unwrap().expect("a fill")
}

/// A picture of one row: black, mid grey, white.
fn three_pixels() -> Picture {
    Picture {
        image: Arc::new(Bitmap {
            width: 3,
            height: 1,
            rgba: vec![0, 0, 0, 255, 128, 128, 128, 255, 255, 255, 255, 255],
        }),
        width: 3.0,
        height: 1.0,
    }
}

fn drawn(picture: &Fill, shape: &str, preset: &str) -> Vec<Step> {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let doc = element("spPr", "", shape);
    let fill = Fill::inside(&doc, doc.root())
        .unwrap()
        .unwrap_or(Fill::None);
    let pictures = |id: &str| (id == "rId1").then(three_pixels);
    let around = Surroundings {
        palette: Palette::new(&theme.colours, ColourMap::default()),
        frame: Frame::upright(BOX),
        group: None,
        pictures: &pictures,
    };
    let shape = outline(
        &Geometry::Preset(preset.to_owned()),
        Size {
            width: BOX.width,
            height: BOX.height,
        },
        &Default::default(),
    )
    .unwrap();
    picture_steps(&shape, picture, &fill, None, &around).unwrap()
}

fn image(step: &Step) -> (&Bitmap, &kernkraft_scene::Crop, &kernkraft_scene::Adjust) {
    let Step::Group { steps, .. } = step else {
        panic!("a clipped picture")
    };
    let Step::Image {
        image,
        crop,
        adjust,
        ..
    } = &steps[0]
    else {
        panic!("a picture")
    };
    (image, crop, adjust)
}

#[test]
fn crop_beyond_the_picture_shows_the_fill() {
    let picture = blip("", "<a:srcRect l=\"-50000\" r=\"25000\"/>");
    let steps = drawn(
        &picture,
        "<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>",
        "rect",
    );
    // The fill is under the picture, which draws nothing beyond its edge.
    assert!(matches!(
        steps[0],
        Step::Fill { ref paint, .. } if *paint == Paint::Solid(Rgba::opaque(255, 0, 0))
    ));
    let (_, crop, _) = image(&steps[1]);
    assert_eq!((crop.left, crop.right), (-0.5, 0.25));
}

#[test]
fn a_picture_is_clipped_to_its_shape() {
    let steps = drawn(&blip("", ""), "<a:noFill/>", "ellipse");
    let Step::Group { clip, .. } = &steps[0] else {
        panic!("a clipped picture")
    };
    assert!(clip.as_ref().unwrap().segments.len() > 4, "an ellipse");
}

#[test]
fn brightness_contrast_transparency_and_grey_are_adjustments() {
    let effects = "<a:grayscl/><a:lum bright=\"20000\" contrast=\"-40000\"/>\
                   <a:alphaModFix amt=\"60000\"/>";
    let steps = drawn(&blip(effects, ""), "<a:noFill/>", "rect");
    let (bitmap, _, adjust) = image(&steps[0]);
    assert!(adjust.grey);
    assert!((adjust.brightness - 0.2).abs() < 1e-9);
    assert!((adjust.contrast + 0.4).abs() < 1e-9);
    assert!((adjust.transparency - 0.4).abs() < 1e-9);
    assert_eq!(*bitmap, *three_pixels().image);
}

#[test]
fn duotone_maps_dark_to_the_first_colour_and_light_to_the_second() {
    let effects =
        "<a:duotone><a:srgbClr val=\"000080\"/><a:schemeClr val=\"accent1\"/></a:duotone>";
    let steps = drawn(&blip(effects, ""), "<a:noFill/>", "rect");
    let (bitmap, ..) = image(&steps[0]);
    assert_eq!(bitmap.rgba[0..4], [0, 0, 128, 255]);
    assert_eq!(bitmap.rgba[8..12], [0, 255, 0, 255]);
}

#[test]
fn a_changed_colour_becomes_the_other_and_two_levels_are_black_and_white() {
    let change = "<a:clrChange><a:clrFrom><a:srgbClr val=\"FFFFFF\"/></a:clrFrom>\
                  <a:clrTo><a:srgbClr val=\"FFFFFF\"><a:alpha val=\"0\"/></a:srgbClr></a:clrTo></a:clrChange>";
    let steps = drawn(&blip(change, ""), "<a:noFill/>", "rect");
    let (bitmap, ..) = image(&steps[0]);
    assert_eq!(bitmap.rgba[3], 255);
    assert_eq!(bitmap.rgba[11], 0);
    let steps = drawn(
        &blip("<a:biLevel thresh=\"10000\"/>", ""),
        "<a:noFill/>",
        "rect",
    );
    let (bitmap, ..) = image(&steps[0]);
    // Mid grey has a linear luminance of 0.22, above the threshold.
    assert_eq!(bitmap.rgba[0..3], [0, 0, 0]);
    assert_eq!(bitmap.rgba[4..7], [255, 255, 255]);
}

#[test]
fn alternate_content_is_the_first_choice_understood_or_the_fallback() {
    let doc = parse(&format!(
        "<a:spPr xmlns:a=\"{NAMESPACE}\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
         xmlns:x=\"urn:x\"><a:noFill/><mc:AlternateContent><mc:Choice Requires=\"x\"><a:grpFill/></mc:Choice>\
         <mc:Fallback><a:solidFill/></mc:Fallback></mc:AlternateContent></a:spPr>"
    ));
    let names = |understood: &[&str]| -> Vec<String> {
        alternate_children(&doc, doc.root(), understood)
            .into_iter()
            .map(|n| doc.name(n).local.to_owned())
            .collect()
    };
    assert_eq!(names(&[]), ["noFill", "solidFill"]);
    assert_eq!(names(&["urn:x"]), ["noFill", "grpFill"]);
}
