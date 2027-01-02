// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Groups: where a child lands, and how its steps are turned there.
//! Positions are worked out by hand.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{element, parse, theme};
use kernkraft_drawing::{
    carry, fill_step, turn_of, turned, ColourMap, Fill, Frame, GroupTransform, Palette,
    Surroundings, TextPlace, Theme,
};
use kernkraft_scene::{FillRule, Paint, Path, Rect, Segment, Step};

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// A group of 200 by 100 pt at the origin, its children given in a space
/// `scale` times as large.
fn group(attributes: &str, scale: f64) -> GroupTransform {
    let doc = element(
        "xfrm",
        attributes,
        &format!(
            "<a:off x=\"0\" y=\"0\"/><a:ext cx=\"2540000\" cy=\"1270000\"/>\
             <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"{}\" cy=\"{}\"/>",
            (2_540_000.0 * scale) as u64,
            (1_270_000.0 * scale) as u64
        ),
    );
    GroupTransform::read(&doc, doc.root()).unwrap()
}

fn close(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
}

fn points(path: &Path) -> Vec<(f64, f64)> {
    path.segments
        .iter()
        .filter_map(|s| match *s {
            Segment::MoveTo(p) | Segment::LineTo(p) => Some(p),
            _ => None,
        })
        .collect()
}

#[test]
fn rotated_child_in_a_flipped_group() {
    let mut child = Frame::upright(rect(20.0, 10.0, 40.0, 20.0));
    child.rotation = 30.0;
    let placed = carry(child, &group("flipH=\"1\"", 1.0));
    assert_eq!(placed.rect, rect(140.0, 10.0, 40.0, 20.0));
    assert!((placed.rotation - 330.0).abs() < 1e-9);
    assert!(placed.flip_horizontal && !placed.flip_vertical);
    // The corner that was the child's top left, turned 30 degrees about
    // (40, 20), stood at (27.68, 1.34); mirrored about x = 100.
    let corner = turn_of(&placed).apply((140.0, 10.0));
    assert!(close(corner, (172.32, 1.34)), "{corner:?}");
}

#[test]
fn a_group_scales_its_children_and_swaps_the_scales_of_a_turned_one() {
    // Children in a space twice as wide and as high: halved.
    let child = Frame::upright(rect(40.0, 20.0, 80.0, 40.0));
    let placed = carry(child, &group("", 2.0));
    assert_eq!(placed.rect, rect(20.0, 10.0, 40.0, 20.0));
    let doc = element(
        "xfrm",
        "",
        "<a:off x=\"0\" y=\"0\"/><a:ext cx=\"2540000\" cy=\"1270000\"/>\
         <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"1270000\" cy=\"1270000\"/>",
    );
    let wide = GroupTransform::read(&doc, doc.root()).unwrap();
    let mut turned_child = Frame::upright(rect(10.0, 10.0, 40.0, 20.0));
    turned_child.rotation = 90.0;
    let placed = carry(turned_child, &wide);
    // Turned on its side, its width is stretched by the group's height (1)
    // and its height by the group's width (2), about the scaled centre.
    assert_eq!(placed.rect, rect(40.0, 0.0, 40.0, 40.0));
}

#[test]
fn a_group_turns_and_then_its_parent() {
    // 200 by 100 turned a quarter: a child at its left end goes to the top.
    let inner = group("rot=\"5400000\"", 1.0);
    let child = Frame::upright(rect(0.0, 40.0, 20.0, 20.0));
    let placed = carry(child, &inner);
    assert!(
        close((placed.rect.x, placed.rect.y), (90.0, -50.0)),
        "{placed:?}"
    );
    assert_eq!(placed.rotation, 90.0);
    let again = carry(placed, &group("flipV=\"1\"", 1.0));
    assert!(
        close((again.rect.x, again.rect.y), (90.0, 130.0)),
        "{again:?}"
    );
    assert_eq!((again.rotation, again.flip_vertical), (270.0, true));
}

#[test]
fn turned_steps_move_their_paths_and_paints() {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let doc = element(
        "spPr",
        "",
        "<a:gradFill><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"000000\"/></a:gs>\
         <a:gs pos=\"100000\"><a:srgbClr val=\"FFFFFF\"/></a:gs></a:gsLst><a:lin ang=\"0\"/></a:gradFill>",
    );
    let fill = Fill::inside(&doc, doc.root()).unwrap().unwrap();
    let mut frame = Frame::upright(rect(0.0, 0.0, 40.0, 20.0));
    let around = Surroundings {
        palette: Palette::new(&theme.colours, ColourMap::default()),
        frame,
        group: None,
        pictures: &|_| None,
    };
    let step = fill_step(&fill, Path::rect(frame.rect), FillRule::NonZero, &around)
        .unwrap()
        .unwrap();
    frame.rotation = 180.0;
    let out = turned(vec![step], &turn_of(&frame));
    let Step::Fill {
        path,
        paint: Paint::Linear { from, to, .. },
        ..
    } = &out[0]
    else {
        panic!("a gradient");
    };
    assert!(close(points(path)[0], (40.0, 20.0)));
    assert!(
        close(*from, (40.0, 10.0)) && close(*to, (0.0, 10.0)),
        "{from:?} {to:?}"
    );
}

#[test]
fn a_group_fill_stays_still_under_a_turned_child() {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let doc = element(
        "spPr",
        "",
        "<a:gradFill><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"000000\"/></a:gs>\
         <a:gs pos=\"100000\"><a:srgbClr val=\"FFFFFF\"/></a:gs></a:gsLst><a:lin ang=\"0\"/></a:gradFill>",
    );
    let gradient = Fill::inside(&doc, doc.root()).unwrap().unwrap();
    let mut child = Frame::upright(rect(20.0, 20.0, 20.0, 20.0));
    child.rotation = 90.0;
    let palette = Palette::new(&theme.colours, ColourMap::default());
    let around = Surroundings {
        palette,
        frame: child,
        group: Some((
            &gradient,
            palette,
            Frame::upright(rect(0.0, 0.0, 200.0, 100.0)),
        )),
        pictures: &|_| None,
    };
    let step = fill_step(
        &Fill::Group,
        Path::rect(child.rect),
        FillRule::NonZero,
        &around,
    )
    .unwrap()
    .unwrap();
    let out = turned(vec![step], &turn_of(&child));
    let Step::Fill {
        paint: Paint::Linear { from, to, .. },
        ..
    } = &out[0]
    else {
        panic!("a gradient");
    };
    // The gradient runs across the group's box, whatever the child does.
    assert!(
        close(*from, (0.0, 50.0)) && close(*to, (200.0, 50.0)),
        "{from:?} {to:?}"
    );
}

#[test]
fn mirrored_text_runs_from_the_right() {
    let place = TextPlace::mirrored(rect(10.0, 20.0, 100.0, 50.0));
    assert_eq!(place.transform.apply((0.0, 0.0)), (110.0, 20.0));
    assert_eq!(place.transform.apply((100.0, 50.0)), (10.0, 70.0));
}
