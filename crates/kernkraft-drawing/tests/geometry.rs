// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Guide formulas, preset and custom shapes. Expected values are worked out
//! by hand from ECMA-376 Part 1, 20.1.9.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{element, parse, theme};
use kernkraft_drawing::{
    drag_handle, outline, preset_names, shape_steps, Adjustments, ColourMap, DrawingError, Fill,
    Frame, Geometry, GuideFault, Line, Outline, Palette, PathFill, Picture, Size, Surroundings,
    Theme,
};
use kernkraft_scene::{Paint, Path, Rect, Rgba, Segment, Step};

const SIZE: Size = Size {
    width: 200.0,
    height: 100.0,
};

fn custom(inner: &str) -> Geometry {
    let doc = element("spPr", "", &format!("<a:custGeom>{inner}</a:custGeom>"));
    Geometry::read(&doc, doc.root()).unwrap().unwrap().0
}

fn shape(name: &str, size: Size, adjust: &Adjustments) -> Outline {
    outline(&Geometry::Preset(name.to_owned()), size, adjust)
        .unwrap_or_else(|e| panic!("{name} at {size:?} with {adjust:?}: {e}"))
}

/// What a formula comes to, read back as the left side of a text box.
fn worked(formula: &str) -> f64 {
    let geometry = custom(&format!(
        "<a:gdLst><a:gd name=\"v\" fmla=\"{formula}\"/>\
         <a:gd name=\"e\" fmla=\"*/ v 12700 1\"/></a:gdLst>\
         <a:rect l=\"e\" t=\"0\" r=\"r\" b=\"b\"/><a:pathLst/>"
    ));
    outline(&geometry, SIZE, &Adjustments::default())
        .unwrap()
        .text_box
        .x
}

#[test]
fn each_formula_operator() {
    let cases = [
        ("val 7", 7.0),
        ("*/ 6 4 3", 8.0),
        ("+- 6 4 3", 7.0),
        ("+/ 6 4 5", 2.0),
        ("?: 1 2 3", 2.0),
        ("?: 0 2 3", 3.0),
        ("abs -5", 5.0),
        ("at2 1 1", 2_700_000.0),
        ("cat2 10 3 4", 6.0),
        ("cos 10 3600000", 5.0),
        ("max 3 9", 9.0),
        ("min 3 9", 3.0),
        ("mod 2 3 6", 7.0),
        ("pin 2 1 5", 2.0),
        ("pin 2 9 5", 5.0),
        ("pin 2 3 5", 3.0),
        ("sat2 10 3 4", 8.0),
        ("sin 10 1800000", 5.0),
        ("sqrt 81", 9.0),
        ("tan 10 2700000", 10.0),
        // The built in guides: a 200 by 100 point shape in EMUs.
        ("*/ wd2 1 12700", 100.0),
        ("*/ hd4 1 12700", 25.0),
        ("*/ ssd8 1 12700", 12.5),
        ("*/ ls 1 12700", 200.0),
        ("*/ 3cd8 1 60000", 135.0),
        // Nothing divided by nothing is nothing, as at the end of an
        // adjustment.
        ("*/ 0 4 0", 0.0),
    ];
    for (formula, expected) in cases {
        let got = worked(formula);
        assert!((got - expected).abs() < 1e-6, "{formula}: {got}");
    }
}

#[test]
fn a_guide_cycle_or_division_by_zero_is_an_error_not_a_panic() {
    let fault = |guides: &str| {
        let geometry = custom(&format!("<a:gdLst>{guides}</a:gdLst><a:pathLst/>"));
        match outline(&geometry, SIZE, &Adjustments::default()) {
            Err(DrawingError::Guide { why, .. }) => why,
            other => panic!("{other:?}"),
        }
    };
    let gd = |name: &str, formula: &str| format!("<a:gd name=\"{name}\" fmla=\"{formula}\"/>");
    assert_eq!(
        fault(&format!("{}{}", gd("a", "+- b2 1 0"), gd("b2", "+- a 1 0"))),
        GuideFault::UnknownName("b2".to_owned())
    );
    assert_eq!(
        fault(&gd("a", "+- a 1 0")),
        GuideFault::UnknownName("a".to_owned())
    );
    assert_eq!(fault(&gd("a", "*/ 1 2 0")), GuideFault::DivisionByZero);
    assert_eq!(
        fault(&gd("a", "+- 1 2")),
        GuideFault::Formula("+- 1 2".to_owned())
    );
    assert_eq!(fault(&gd("a", "sqrt -4")), GuideFault::NotFinite);
    assert!(matches!(
        outline(
            &Geometry::Preset("noSuchShape".to_owned()),
            SIZE,
            &Adjustments::default()
        ),
        Err(DrawingError::UnknownShape(_))
    ));
}

fn points(path: &Path) -> Vec<(f64, f64)> {
    path.segments
        .iter()
        .flat_map(|s| match *s {
            Segment::MoveTo(a) | Segment::LineTo(a) => vec![a],
            Segment::QuadTo(a, b) => vec![a, b],
            Segment::CubicTo(a, b, c) => vec![a, b, c],
            Segment::Close => vec![],
        })
        .collect()
}

#[test]
fn every_preset_yields_a_closed_or_open_path_inside_reason() {
    let sizes = [(200.0, 100.0), (40.0, 300.0), (500.0, 0.0)];
    let names: Vec<_> = preset_names().collect();
    assert_eq!(names.len(), 187);
    for name in names {
        for (width, height) in sizes {
            let got = shape(name, Size { width, height }, &Adjustments::default());
            assert!(!got.paths.is_empty(), "{name}");
            // Callouts and arrows reach outside their box, but not far.
            let reach = 2.0 * f64::max(width, height);
            for path in &got.paths {
                assert!(
                    matches!(path.path.segments.first(), Some(Segment::MoveTo(_))),
                    "{name} does not start with a move"
                );
                for (x, y) in points(&path.path) {
                    assert!(
                        x >= -reach && x <= width + reach && y >= -reach && y <= height + reach,
                        "{name} at {width}x{height}: ({x}, {y})"
                    );
                }
            }
        }
    }
}

#[test]
fn every_preset_survives_its_adjustments_at_their_ends() {
    assert_eq!(preset_names().count(), 187);
    for name in preset_names() {
        for value in [0, 100_000, -100_000] {
            let adjust: Vec<(String, i64)> = (0..9)
                .map(|i| match i {
                    0 => ("adj".to_owned(), value),
                    n => (format!("adj{n}"), value),
                })
                .collect();
            let adjust: Vec<(&str, i64)> = adjust.iter().map(|(n, v)| (n.as_str(), *v)).collect();
            shape(name, SIZE, &Adjustments::values(&adjust));
        }
    }
}

#[test]
fn round_rect_radius_is_its_guide() {
    // The radius is adj/100000 of the short side; the text box is inset by
    // 29289/100000 of the radius.
    let got = shape("roundRect", SIZE, &Adjustments::values(&[("adj", 25_000)]));
    let path = &got.paths[0].path;
    assert_eq!(path.segments[0], Segment::MoveTo((0.0, 25.0)));
    let Segment::CubicTo(_, _, end) = path.segments[1] else {
        panic!("no corner");
    };
    assert!((end.0 - 25.0).abs() < 1e-9 && end.1.abs() < 1e-9, "{end:?}");
    assert!((got.text_box.x - 7.32225).abs() < 1e-5);
    assert!((got.text_box.width - 185.3555).abs() < 1e-4);
    // Unset, the adjustment is the definition's 16667.
    let plain = shape("roundRect", SIZE, &Adjustments::default());
    let start = points(&plain.paths[0].path)[0];
    assert!((start.1 - 16.667).abs() < 1e-9, "{start:?}");
    assert_eq!(plain.handles[0].first.as_ref().unwrap().max, 50_000.0);
}

#[test]
fn an_arc_ends_where_its_angle_is_seen_from_the_centre() {
    // An ellipse 200 by 100: from its right end, 45 degrees round.
    let geometry = custom(
        "<a:pathLst><a:path><a:moveTo><a:pt x=\"r\" y=\"vc\"/></a:moveTo>\
         <a:arcTo wR=\"wd2\" hR=\"hd2\" stAng=\"0\" swAng=\"2700000\"/></a:path></a:pathLst>",
    );
    let got = outline(&geometry, SIZE, &Adjustments::default()).unwrap();
    let end = *points(&got.paths[0].path).last().unwrap();
    // On the ellipse, as far right of the centre as below it.
    let along = (1.0_f64 / (1.0 / 1e4 + 1.0 / 2500.0)).sqrt();
    assert!(
        (end.0 - 100.0 - along).abs() < 1e-6 && (end.1 - 50.0 - along).abs() < 1e-6,
        "{end:?}"
    );
}

#[test]
fn custom_paths_scale_from_their_own_space() {
    let geometry = custom(
        "<a:pathLst><a:path w=\"10\" h=\"20\" fill=\"darken\" stroke=\"0\">\
         <a:moveTo><a:pt x=\"0\" y=\"0\"/></a:moveTo><a:lnTo><a:pt x=\"10\" y=\"10\"/></a:lnTo>\
         <a:quadBezTo><a:pt x=\"5\" y=\"20\"/><a:pt x=\"0\" y=\"20\"/></a:quadBezTo><a:close/></a:path></a:pathLst>",
    );
    let got = outline(&geometry, SIZE, &Adjustments::default()).unwrap();
    let path = &got.paths[0];
    assert_eq!((path.fill, path.stroke), (PathFill::Darken, false));
    assert_eq!(
        points(&path.path),
        [(0.0, 0.0), (200.0, 50.0), (100.0, 100.0), (0.0, 100.0)]
    );
    assert_eq!(got.text_box.width, 200.0);
}

#[test]
fn up_arrow_is_down_arrow_turned_over() {
    let up = shape("upArrow", SIZE, &Adjustments::default());
    let down = shape("downArrow", SIZE, &Adjustments::default());
    let mut turned: Vec<_> = points(&down.paths[0].path)
        .into_iter()
        .map(|(x, y)| (x, SIZE.height - y))
        .collect();
    let mut got = points(&up.paths[0].path);
    let order = |a: &(f64, f64), b: &(f64, f64)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1));
    turned.sort_by(order);
    got.sort_by(order);
    assert_eq!(got, turned);
}

#[test]
fn each_path_takes_the_fill_as_its_kind_says() {
    let rect = |fill: &str| {
        format!(
            "<a:path fill=\"{fill}\" stroke=\"0\"><a:moveTo><a:pt x=\"l\" y=\"t\"/></a:moveTo>\
             <a:lnTo><a:pt x=\"r\" y=\"b\"/></a:lnTo><a:close/></a:path>"
        )
    };
    let paths: String = [
        "norm",
        "darken",
        "darkenLess",
        "lighten",
        "lightenLess",
        "none",
    ]
    .iter()
    .map(|kind| rect(kind))
    .collect();
    let got = outline(
        &custom(&format!("<a:pathLst>{paths}</a:pathLst>")),
        SIZE,
        &Adjustments::default(),
    )
    .unwrap();
    let theme = Theme::read(&parse(&theme())).unwrap();
    let none = |_: &str| -> Option<Picture> { None };
    let around = Surroundings {
        palette: Palette::new(&theme.colours, ColourMap::default()),
        frame: Frame::upright(Rect {
            x: 0.0,
            y: 0.0,
            width: SIZE.width,
            height: SIZE.height,
        }),
        group: None,
        pictures: &none,
    };
    let doc = element(
        "spPr",
        "",
        "<a:solidFill><a:srgbClr val=\"2E75B6\"/></a:solidFill>\
         <a:ln><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill></a:ln>",
    );
    let fill = Fill::inside(&doc, doc.root()).unwrap().unwrap();
    let line = doc.children(doc.root()).nth(1).unwrap();
    let line = Line::read(&doc, line).unwrap();
    let steps = shape_steps(&got, &fill, Some(&line), &around).unwrap();
    // PowerPoint's colours for these kinds of 2E75B6, to within one step.
    let expected = [0x2E75B6_u32, 0x1C466D, 0x255E92, 0x82ACD3, 0x5790C4];
    assert_eq!(steps.len(), expected.len());
    for (step, want) in steps.iter().zip(expected) {
        let Step::Fill {
            paint: Paint::Solid(Rgba { r, g, b, .. }),
            ..
        } = step
        else {
            panic!("not a solid fill");
        };
        let [_, wr, wg, wb] = want.to_be_bytes();
        for (got, want) in [(*r, wr), (*g, wg), (*b, wb)] {
            assert!(got.abs_diff(want) <= 1, "{r},{g},{b}: {got} is not {want}");
        }
    }
    // A path that is stroked takes the line.
    let square = shape("rect", SIZE, &Adjustments::default());
    let steps = shape_steps(&square, &fill, Some(&line), &around).unwrap();
    assert!(matches!(
        steps[..],
        [Step::Fill { .. }, Step::Stroke { .. }]
    ));
}

const SQUARE: Size = Size {
    width: 100.0,
    height: 100.0,
};

fn dragged(name: &str, size: Size, handle: usize, to: (f64, f64)) -> Vec<(String, i64)> {
    let geometry = Geometry::Preset(name.to_owned());
    drag_handle(&geometry, size, &Adjustments::default(), handle, to).unwrap()
}

fn values(pairs: &[(&str, i64)]) -> Vec<(String, i64)> {
    pairs.iter().map(|&(n, v)| (n.to_owned(), v)).collect()
}

#[test]
fn a_dragged_handle_sets_the_value_that_puts_it_there() {
    // roundRect: the handle stands at x = ss * adj / 100000, adj in 0..50000,
    // and ss is 60 in a box of 100 by 60.
    let size = Size {
        width: 100.0,
        height: 60.0,
    };
    let drag = |to| dragged("roundRect", size, 0, to);
    assert_eq!(drag((15.0, 0.0)), values(&[("adj", 25_000)]));
    // Past either end the value is the limit.
    assert_eq!(drag((1_000.0, 0.0)), values(&[("adj", 50_000)]));
    assert_eq!(drag((-20.0, 40.0)), values(&[("adj", 0)]));
    // Where the handle already stands nothing changes: 16667 is the default.
    assert_eq!(drag((10.000_2, 0.0)), values(&[]));
}

#[test]
fn a_handle_of_two_values_sets_both() {
    // wedgeRectCallout: the tip stands at (w/2 + w * adj1 / 100000,
    // h/2 + h * adj2 / 100000).
    assert_eq!(
        dragged("wedgeRectCallout", SQUARE, 0, (0.0, 0.0)),
        values(&[("adj1", -50_000), ("adj2", -50_000)])
    );
}

#[test]
fn a_polar_handle_turns_with_the_pointer() {
    // pie: the first handle stands on the ellipse at the angle adj1, in
    // 60000ths of a degree. Straight below the centre is 90 degrees.
    let found = dragged("pie", SQUARE, 0, (50.0, 100.0));
    assert_eq!(found, values(&[("adj1", 5_400_000)]));
}

#[test]
fn a_custom_shape_s_handle_is_dragged_too() {
    let geometry = custom(
        "<a:avLst><a:gd name=\"a\" fmla=\"val 10000\"/></a:avLst>\
         <a:gdLst><a:gd name=\"x\" fmla=\"*/ w a 100000\"/></a:gdLst>\
         <a:ahLst><a:ahXY gdRefX=\"a\" minX=\"0\" maxX=\"100000\"><a:pos x=\"x\" y=\"0\"/></a:ahXY></a:ahLst>\
         <a:pathLst/>",
    );
    let found = drag_handle(&geometry, SIZE, &Adjustments::default(), 0, (50.0, 0.0)).unwrap();
    assert_eq!(found, values(&[("a", 25_000)]));
}

#[test]
fn a_handle_that_is_not_there_is_an_error() {
    let geometry = Geometry::Preset("rect".to_owned());
    let found = drag_handle(&geometry, SIZE, &Adjustments::default(), 0, (0.0, 0.0));
    assert!(matches!(found, Err(DrawingError::NoHandle(0))), "{found:?}");
}
