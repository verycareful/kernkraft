// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Fills, lines and style references. Gradient expectations are those
//! PowerPoint writes into its PDF export of the same attributes; the rest is
//! worked out by hand.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{element, parse, theme};
use kernkraft_drawing::{
    fill_step, line_step, paint, ColourMap, DrawingError, Fill, Frame, Line, Palette, Picture,
    ShapeStyle, Surroundings, Theme, ThemeFont,
};
use kernkraft_scene::{
    Bitmap, Cap, Dash, EndKind, EndSize, FillRule, Join, Paint, Path, Rect, Rgba, Space, Step,
    Stops,
};

const BOX: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 400.0,
    height: 240.0,
};

fn loaded() -> Theme {
    Theme::read(&parse(&theme())).unwrap()
}

fn fill(inner: &str) -> Fill {
    let doc = element("spPr", "", inner);
    Fill::inside(&doc, doc.root()).unwrap().expect("a fill")
}

fn line(xml: &str) -> Line {
    let doc = element("spPr", "", xml);
    let ln = doc.children(doc.root()).next().unwrap();
    Line::read(&doc, ln).unwrap()
}

fn no_pictures(_: &str) -> Option<Picture> {
    None
}

fn around(theme: &Theme, frame: Frame) -> Surroundings<'_> {
    Surroundings {
        palette: Palette::new(&theme.colours, ColourMap::default()),
        frame,
        group: None,
        pictures: &no_pictures,
    }
}

fn painted(inner: &str, frame: Frame) -> Paint {
    let theme = loaded();
    paint(
        &fill(inner),
        &Path::rect(frame.rect),
        &around(&theme, frame),
    )
    .unwrap()
    .expect("a paint")
}

fn two_stops(rest: &str) -> String {
    format!(
        "<a:gradFill {rest}><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"FFC800\"/></a:gs>\
         <a:gs pos=\"100000\"><a:srgbClr val=\"FFFFFF\"/></a:gs></a:gsLst>"
    )
}

fn linear(attributes: &str, course: &str) -> String {
    format!("{}{course}</a:gradFill>", two_stops(attributes))
}

fn ends(paint: &Paint) -> ((f64, f64), (f64, f64)) {
    match paint {
        Paint::Linear { from, to, .. } => (*from, *to),
        other => panic!("not linear: {other:?}"),
    }
}

fn near(a: (f64, f64), b: (f64, f64)) {
    assert!(
        (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05,
        "{a:?} is not {b:?}"
    );
}

#[test]
fn linear_angle_scaled_follows_the_box() {
    // At 45 degrees on a 400 by 240 box, PowerPoint's axis runs through the
    // centre at 59.04 degrees and reaches 205.8 to each side.
    let scaled = linear("", "<a:lin ang=\"2700000\" scaled=\"1\"/>");
    let (from, to) = ends(&painted(&scaled, Frame::upright(BOX)));
    near(from, (94.12, -56.47));
    near(to, (305.88, 296.47));
    // Unscaled, the axis keeps its 45 degrees and reaches the corners' bands.
    let plain = linear("", "<a:lin ang=\"2700000\" scaled=\"0\"/>");
    let (from, to) = ends(&painted(&plain, Frame::upright(BOX)));
    near(from, (40.0, -40.0));
    near(to, (360.0, 280.0));
    let down = linear("", "<a:lin ang=\"5400000\" scaled=\"1\"/>");
    let (from, to) = ends(&painted(&down, Frame::upright(BOX)));
    near(from, (200.0, 0.0));
    near(to, (200.0, 240.0));
}

#[test]
fn rotate_with_shape_false_keeps_the_gradient_still() {
    let across = "<a:lin ang=\"0\" scaled=\"1\"/>";
    let turned = Frame {
        rotation: 90.0,
        ..Frame::upright(BOX)
    };
    // On the slide the turned box is 240 wide about (200, 120). The gradient
    // runs from its left to its right: in the shape's space, from the middle
    // of the bottom side to the middle of the top side.
    let still = linear("rotWithShape=\"0\"", across);
    let (from, to) = ends(&painted(&still, turned));
    near(from, (200.0, 240.0));
    near(to, (200.0, 0.0));
    let turning = linear("rotWithShape=\"1\"", across);
    let (from, to) = ends(&painted(&turning, turned));
    near(from, (0.0, 120.0));
    near(to, (400.0, 120.0));
    let mirrored = Frame {
        flip_horizontal: true,
        ..Frame::upright(BOX)
    };
    let (from, to) = ends(&painted(&still, mirrored));
    near(from, (400.0, 120.0));
    near(to, (0.0, 120.0));
}

fn stops(paint: Paint) -> Stops {
    match paint {
        Paint::Linear { stops, .. } | Paint::Rect { stops, .. } => stops,
        other => panic!("unexpected paint: {other:?}"),
    }
}

fn stop_near(stops: &Stops, at: f64, expected: [u8; 3]) {
    let (_, c) = stops
        .list
        .iter()
        .find(|s| (s.0 - at).abs() < 1e-9)
        .expect("a stop there");
    for (got, want) in [c.r, c.g, c.b].into_iter().zip(expected) {
        assert!(got.abs_diff(want) <= 1, "{c:?} at {at} is not {expected:?}");
    }
}

#[test]
fn two_stops_blend_along_powerpoints_curve() {
    let down = linear("", "<a:lin ang=\"5400000\" scaled=\"1\"/>");
    let got = stops(painted(&down, Frame::upright(BOX)));
    assert_eq!(got.space, Space::Linear);
    stop_near(&got, 0.0, [255, 200, 0]);
    stop_near(&got, 0.25, [255, 209, 106]);
    stop_near(&got, 0.5, [255, 230, 188]);
    stop_near(&got, 1.0, [255, 255, 255]);
}

#[test]
fn three_stops_mix_on_their_srgb_values() {
    let xml = "<a:gradFill><a:gsLst>\
        <a:gs pos=\"100000\"><a:srgbClr val=\"005CBF\"/></a:gs>\
        <a:gs pos=\"0\"><a:srgbClr val=\"03D4A8\"/></a:gs>\
        <a:gs pos=\"25000\"><a:srgbClr val=\"21D6E0\"/></a:gs></a:gsLst>\
        <a:lin ang=\"0\"/></a:gradFill>";
    let got = stops(painted(xml, Frame::upright(BOX)));
    assert_eq!(got.space, Space::Srgb);
    assert_eq!(
        got.list,
        [
            (0.0, Rgba::opaque(0x03, 0xD4, 0xA8)),
            (0.25, Rgba::opaque(0x21, 0xD6, 0xE0)),
            (1.0, Rgba::opaque(0x00, 0x5C, 0xBF)),
        ]
    );
}

#[test]
fn a_rectangle_gradient_runs_from_its_focus_to_its_tile() {
    // PowerPoint's 'from corner': the focus is the box's top left corner and
    // the tile the box twice as wide and high about it.
    let xml = linear(
        "",
        "<a:path path=\"rect\"><a:fillToRect r=\"100000\" b=\"100000\"/></a:path>\
         <a:tileRect l=\"-100000\" t=\"-100000\"/>",
    );
    let Paint::Rect { inner, outer, .. } = painted(&xml, Frame::upright(BOX)) else {
        panic!("not a rectangle gradient");
    };
    assert_eq!(
        (inner.x, inner.y, inner.width, inner.height),
        (0.0, 0.0, 0.0, 0.0)
    );
    assert_eq!(
        (outer.x, outer.y, outer.width, outer.height),
        (-400.0, -240.0, 800.0, 480.0)
    );
}

#[test]
fn a_pattern_takes_powerpoints_tile_and_the_fill_colours() {
    let xml =
        "<a:pattFill prst=\"pct50\"><a:fgClr><a:schemeClr val=\"accent2\"/></a:fgClr></a:pattFill>";
    assert_eq!(
        painted(xml, Frame::upright(BOX)),
        Paint::Pattern {
            rows: [0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55],
            cell: 0.75,
            foreground: Rgba::opaque(255, 0, 0),
            background: Rgba::WHITE,
        }
    );
}

fn square() -> Picture {
    Picture {
        image: Arc::new(Bitmap {
            width: 2,
            height: 2,
            rgba: vec![255; 16],
        }),
        width: 100.0,
        height: 60.0,
    }
}

const PICTURE: &str =
    "<a:blipFill xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
    <a:blip r:embed=\"rId2\"/>";

#[test]
fn a_stretched_picture_is_cut_to_the_shape() {
    let theme = loaded();
    let pictures = |id: &str| (id == "rId2").then(square);
    let around = Surroundings {
        pictures: &pictures,
        ..around(&theme, Frame::upright(BOX))
    };
    let xml = format!(
        "{PICTURE}<a:srcRect l=\"25000\"/><a:stretch><a:fillRect r=\"50000\"/></a:stretch></a:blipFill>"
    );
    let outline = Path::ellipse(BOX);
    let step = fill_step(&fill(&xml), outline.clone(), FillRule::EvenOdd, &around)
        .unwrap()
        .expect("a step");
    let Step::Group { steps, clip, .. } = step else {
        panic!("not a group");
    };
    assert_eq!(clip, Some(outline));
    let Step::Image {
        placement, crop, ..
    } = &steps[0]
    else {
        panic!("not a picture");
    };
    assert_eq!(placement.apply((0.0, 0.0)), (0.0, 0.0));
    assert_eq!(placement.apply((1.0, 1.0)), (200.0, 240.0));
    assert_eq!(crop.left, 0.25);
}

#[test]
fn a_tiled_picture_starts_at_its_corner() {
    let theme = loaded();
    let pictures = |_: &str| Some(square());
    let around = Surroundings {
        pictures: &pictures,
        ..around(&theme, Frame::upright(BOX))
    };
    let xml = format!(
        "{PICTURE}<a:tile tx=\"127000\" sx=\"50000\" sy=\"100000\" algn=\"br\" flip=\"x\"/></a:blipFill>"
    );
    let got = paint(&fill(&xml), &Path::rect(BOX), &around).unwrap();
    let Some(Paint::Tile {
        placement,
        mirror_x,
        mirror_y,
        ..
    }) = got
    else {
        panic!("not tiled");
    };
    assert_eq!(placement.apply((0.0, 0.0)), (360.0, 180.0));
    assert_eq!(placement.apply((1.0, 1.0)), (410.0, 240.0));
    assert!(mirror_x && !mirror_y);
    let missing = paint(
        &fill(&xml),
        &Path::rect(BOX),
        &crate::around(&theme, Frame::upright(BOX)),
    );
    assert!(matches!(missing, Err(DrawingError::MissingPicture(_))));
}

#[test]
fn a_group_fill_takes_the_group_fill() {
    let theme = loaded();
    let group = fill("<a:solidFill><a:srgbClr val=\"123456\"/></a:solidFill>");
    let mut around = around(&theme, Frame::upright(BOX));
    let own = fill("<a:grpFill/>");
    assert_eq!(paint(&own, &Path::rect(BOX), &around).unwrap(), None);
    around.group = Some((&group, around.palette, Frame::upright(BOX)));
    assert_eq!(
        paint(&own, &Path::rect(BOX), &around).unwrap(),
        Some(Paint::Solid(Rgba::opaque(0x12, 0x34, 0x56)))
    );
}

fn style(line: u32, fill: u32) -> ShapeStyle {
    let inner = format!(
        "<a:lnRef idx=\"{line}\"><a:schemeClr val=\"accent2\"/></a:lnRef>\
         <a:fillRef idx=\"{fill}\"><a:schemeClr val=\"accent1\"/></a:fillRef>\
         <a:effectRef idx=\"0\"><a:schemeClr val=\"accent1\"/></a:effectRef>\
         <a:fontRef idx=\"minor\"><a:schemeClr val=\"lt1\"/></a:fontRef>"
    );
    let doc = element("style", "", &inner);
    ShapeStyle::read(&doc, doc.root()).unwrap()
}

#[test]
fn style_references_pick_the_theme_fill_with_their_colour() {
    let theme = loaded();
    let palette = Palette::new(&theme.colours, ColourMap::default());
    let colour = |number| {
        let style = style(1, number);
        assert_eq!(style.font, ThemeFont::Minor);
        theme.styled_fill(&style.fill, palette).map(|picked| {
            picked.map(|(fill, palette)| match fill {
                Fill::Solid(c) => Some(c.resolve(&palette).unwrap().to_rgba()),
                _ => None,
            })
        })
    };
    assert_eq!(colour(0).unwrap(), None);
    assert_eq!(colour(1000).unwrap(), None);
    assert_eq!(colour(1).unwrap(), Some(Some(Rgba::opaque(0, 255, 0))));
    assert_eq!(colour(2).unwrap(), Some(Some(Rgba::opaque(0, 0xBC, 0))));
    assert_eq!(colour(3).unwrap(), Some(None));
    assert_eq!(colour(1001).unwrap(), Some(Some(Rgba::opaque(0, 0, 255))));
    assert!(matches!(colour(4), Err(DrawingError::NoStyle(4))));
}

#[test]
fn a_shape_line_keeps_what_it_says_over_the_theme_line() {
    let theme = loaded();
    let palette = Palette::new(&theme.colours, ColourMap::default());
    let (styled, palette) = theme
        .styled_line(&style(1, 0).line, palette)
        .unwrap()
        .unwrap();
    let own = line(
        "<a:ln w=\"50800\"><a:prstDash val=\"lgDash\"/><a:headEnd type=\"stealth\" len=\"lg\"/></a:ln>",
    );
    let merged = own.over(styled);
    let stroke = merged.stroke();
    assert_eq!(stroke.width, 4.0);
    assert_eq!(stroke.cap, Cap::Flat);
    assert_eq!(stroke.join, Join::Miter { limit: 8.0 });
    assert_eq!(stroke.dash, Dash::LargeDash);
    let head = stroke.head.unwrap();
    assert_eq!(
        (head.kind, head.width, head.length),
        (EndKind::Stealth, EndSize::Medium, EndSize::Large)
    );
    assert_eq!(stroke.tail, None);
    let around = Surroundings {
        palette,
        ..around(&theme, Frame::upright(BOX))
    };
    let step = line_step(&merged, Path::rect(BOX), &around)
        .unwrap()
        .unwrap();
    let Step::Stroke { paint, .. } = step else {
        panic!("not a stroke");
    };
    assert_eq!(paint, Paint::Solid(Rgba::opaque(255, 0, 0)));
}

#[test]
fn an_inset_line_is_cut_to_the_outline_and_no_fill_draws_none() {
    let theme = loaded();
    let around = around(&theme, Frame::upright(BOX));
    let inset = line(
        "<a:ln algn=\"in\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill>\
         <a:custDash><a:ds d=\"300000\" sp=\"100000\"/></a:custDash></a:ln>",
    );
    assert_eq!(inset.stroke().width, 0.75);
    assert_eq!(inset.stroke().cap, Cap::Square);
    assert_eq!(inset.stroke().dash, Dash::Custom(vec![(3.0, 1.0)]));
    let outline = Path::rect(BOX);
    let step = line_step(&inset, outline.clone(), &around)
        .unwrap()
        .unwrap();
    let Step::Group { steps, clip, .. } = step else {
        panic!("not a group");
    };
    assert_eq!(clip, Some(outline.clone()));
    assert!(matches!(&steps[0], Step::Stroke { stroke, .. } if stroke.width == 1.5));
    let none = line("<a:ln w=\"12700\"><a:noFill/></a:ln>");
    assert!(line_step(&none, outline, &around).unwrap().is_none());
}
