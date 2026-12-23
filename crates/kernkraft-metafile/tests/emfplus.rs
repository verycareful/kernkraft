// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! EMF+ records ([MS-EMFPLUS] 2.3) in EMF comments, painted a pixel of the
//! device to a pixel.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kernkraft_metafile::Picture;
use kernkraft_scene::{Pixels, Step};

const HEADER: u16 = 0x4001;
const GET_DC: u16 = 0x4004;
const OBJECT: u16 = 0x4008;
const CLEAR: u16 = 0x4009;
const FILL_RECTS: u16 = 0x400A;
const DRAW_RECTS: u16 = 0x400B;
const FILL_POLYGON: u16 = 0x400C;
const DRAW_LINES: u16 = 0x400D;
const FILL_ELLIPSE: u16 = 0x400E;
const FILL_PIE: u16 = 0x4010;
const FILL_REGION: u16 = 0x4013;
const FILL_PATH: u16 = 0x4014;
const FILL_CLOSED_CURVE: u16 = 0x4016;
const DRAW_BEZIERS: u16 = 0x4019;
const DRAW_IMAGE: u16 = 0x401A;
const DRAW_IMAGE_POINTS: u16 = 0x401B;
const DRAW_STRING: u16 = 0x401C;
const SAVE: u16 = 0x4025;
const RESTORE: u16 = 0x4026;
const TRANSLATE: u16 = 0x402D;
const SCALE: u16 = 0x402E;
const PAGE: u16 = 0x4030;
const RESET_CLIP: u16 = 0x4031;
const CLIP_RECT: u16 = 0x4032;
const DRIVER_STRING: u16 = 0x4036;

const COLOUR: u16 = 0x8000;
const SHORT: u16 = 0x4000;
const VERSION: i32 = 0xDBC0_1002u32 as i32;

/// An `ARGB` value.
fn argb(rgb: [u8; 3]) -> i32 {
    i32::from_le_bytes([rgb[2], rgb[1], rgb[0], 255])
}

fn header() -> Vec<u8> {
    pr(HEADER, 1, &longs(&[VERSION, 0, 96, 96]))
}

fn fill_rect(rgb: [u8; 3], x: i16, y: i16, w: i16, h: i16) -> Vec<u8> {
    let data = [longs(&[argb(rgb), 1]), shorts(&[x, y, w, h])].concat();
    pr(FILL_RECTS, COLOUR | SHORT, &data)
}

fn red_rect(x: i16, y: i16, w: i16, h: i16) -> Vec<u8> {
    fill_rect([255, 0, 0], x, y, w, h)
}

/// An object of type `kind` in place `id`.
fn object(kind: u16, id: u16, data: &[u8]) -> Vec<u8> {
    pr(OBJECT, kind << 8 | id, data)
}

fn solid(rgb: [u8; 3]) -> Vec<u8> {
    longs(&[VERSION, 0, argb(rgb)])
}

fn pen(width: f32, rgb: [u8; 3]) -> Vec<u8> {
    let mut data = longs(&[VERSION, 0, 0, 0]);
    data.extend(floats(&[width]));
    data.extend(solid(rgb));
    data
}

fn plus_picture(records: &[Vec<u8>]) -> Picture {
    let mut all = vec![header()];
    all.extend_from_slice(records);
    draw(&emf(100, 100, &[plus(&all)])).unwrap()
}

fn drawn(records: &[Vec<u8>]) -> Pixels {
    painted(&plus_picture(records), 4.0 / 3.0)
}

#[test]
fn gdi_records_draw_only_after_get_dc() {
    let gdi = |x: i32| emr(43, &longs(&[x, 0, x + 20, 20]));
    let brush = emr(37, &0x8000_0004u32.to_le_bytes());
    let file = emf(
        100,
        100,
        &[
            plus(&[header(), red_rect(0, 50, 20, 20)]),
            brush,
            gdi(0),
            plus(&[pr(GET_DC, 0, &[])]),
            gdi(40),
            plus(&[red_rect(50, 50, 20, 20)]),
            gdi(70),
        ],
    );
    let pixels = painted(&draw(&file).unwrap(), 4.0 / 3.0);
    assert_eq!(at(&pixels, 10, 60), RED);
    assert_eq!(at(&pixels, 10, 10), NOTHING);
    assert_eq!(at(&pixels, 50, 10), BLACK);
    assert_eq!(at(&pixels, 60, 60), RED);
    assert_eq!(at(&pixels, 80, 10), NOTHING);
}

#[test]
fn transforms_prepend_and_append_and_states_come_back() {
    let pair = |kind, flags, x, y| pr(kind, flags, &floats(&[x, y]));
    let pixels = drawn(&[
        pr(SAVE, 0, &longs(&[1])),
        pair(SCALE, 0, 2.0, 2.0),
        // Prepended, the move is scaled too.
        pair(TRANSLATE, 0, 10.0, 0.0),
        red_rect(0, 0, 10, 10),
        pair(TRANSLATE, 0x2000, 0.0, 40.0),
        red_rect(0, 0, 10, 10),
        pr(RESTORE, 0, &longs(&[1])),
        red_rect(80, 80, 10, 10),
    ]);
    assert_eq!(at(&pixels, 30, 10), RED);
    assert_eq!(at(&pixels, 15, 10), NOTHING);
    assert_eq!(at(&pixels, 30, 50), RED);
    assert_eq!(at(&pixels, 85, 85), RED);
}

#[test]
fn the_page_unit_scales_the_world() {
    let inches = pr(PAGE, 4, &floats(&[0.5]));
    let pixels = drawn(&[
        inches,
        pr(FILL_RECTS, COLOUR, &{
            [
                longs(&[argb([255, 0, 0]), 1]),
                floats(&[0.0, 0.0, 1.0, 1.0]),
            ]
            .concat()
        }),
    ]);
    assert_eq!(at(&pixels, 40, 40), RED);
    assert_eq!(at(&pixels, 55, 55), NOTHING);
}

#[test]
fn paths_of_every_encoding_are_filled() {
    let types = [0u8, 1, 1, 0x81];
    let floats_path = [
        longs(&[VERSION, 4, 0]),
        floats(&[0.0, 0.0, 30.0, 0.0, 30.0, 30.0, 0.0, 30.0]),
        types.to_vec(),
    ]
    .concat();
    let short_path = [
        longs(&[VERSION, 4, 0x4000]),
        shorts(&[40, 0, 70, 0, 70, 30, 40, 30]),
        types.to_vec(),
    ]
    .concat();
    // Relative points of seven bits, and the types run length coded.
    let mut relative = longs(&[VERSION, 4, 0x0800]);
    relative.extend([0, 40, 30, 0, 0, 30, 0x80 | 0x7F, 0xE2, 0]);
    relative.extend([1, 0, 2, 1, 1, 0x81]);
    let fill = |id| pr(FILL_PATH, COLOUR | id, &longs(&[argb([255, 0, 0])]));
    let pixels = drawn(&[
        object(3, 0, &floats_path),
        fill(0),
        object(3, 1, &short_path),
        fill(1),
        object(3, 2, &relative),
        fill(2),
    ]);
    assert_eq!(at(&pixels, 15, 15), RED);
    assert_eq!(at(&pixels, 55, 15), RED);
    assert_eq!(at(&pixels, 15, 55), RED);
    assert_eq!(at(&pixels, 55, 55), NOTHING);
}

#[test]
fn pens_and_brushes_of_objects_draw_shapes() {
    let lines = [longs(&[2]), shorts(&[10, 90, 90, 90])].concat();
    let beziers = [longs(&[4]), shorts(&[10, 70, 30, 70, 60, 70, 90, 70])].concat();
    let rects = [longs(&[1]), shorts(&[60, 10, 30, 30])].concat();
    let triangle = [longs(&[0, 3]), shorts(&[0, 0, 30, 0, 0, 30])].concat();
    let curve = [
        longs(&[0]),
        floats(&[0.0]),
        longs(&[4]),
        shorts(&[30, 30, 60, 30, 60, 60, 30, 60]),
    ]
    .concat();
    let pixels = drawn(&[
        object(1, 0, &solid([0, 255, 0])),
        object(2, 1, &pen(4.0, [0, 0, 255])),
        pr(DRAW_LINES, SHORT | 1, &lines),
        pr(DRAW_BEZIERS, SHORT | 1, &beziers),
        pr(DRAW_RECTS, SHORT | 1, &rects),
        pr(FILL_POLYGON, SHORT, &triangle),
        pr(FILL_CLOSED_CURVE, SHORT, &curve),
    ]);
    assert_eq!(at(&pixels, 50, 90), BLUE);
    assert_eq!(at(&pixels, 50, 70), BLUE);
    assert_eq!(at(&pixels, 75, 10), BLUE);
    assert_eq!(at(&pixels, 75, 25), NOTHING);
    assert_eq!(at(&pixels, 5, 5), GREEN);
    assert_eq!(at(&pixels, 45, 45), GREEN);
}

#[test]
fn ellipses_and_pies_turn_clockwise() {
    let ellipse = [longs(&[argb([255, 0, 0])]), shorts(&[0, 0, 40, 40])].concat();
    // From east a quarter clockwise: down and right.
    let pie = [
        longs(&[argb([255, 0, 0])]),
        floats(&[0.0, 90.0]),
        shorts(&[50, 50, 50, 50]),
    ]
    .concat();
    let pixels = drawn(&[
        pr(FILL_ELLIPSE, COLOUR | SHORT, &ellipse),
        pr(FILL_PIE, COLOUR | SHORT, &pie),
    ]);
    assert_eq!(at(&pixels, 20, 20), RED);
    assert_eq!(at(&pixels, 2, 2), NOTHING);
    assert_eq!(at(&pixels, 85, 85), RED);
    assert_eq!(at(&pixels, 65, 65), NOTHING);
}

#[test]
fn gradient_hatch_and_clear_fill() {
    let linear = [
        longs(&[VERSION, 4, 0, 0]),
        floats(&[0.0, 0.0, 100.0, 100.0]),
        longs(&[argb([255, 0, 0]), argb([0, 0, 255]), 0, 0]),
    ]
    .concat();
    let gradient = drawn(&[
        object(1, 0, &linear),
        pr(
            FILL_RECTS,
            SHORT,
            &[longs(&[0, 1]), shorts(&[0, 0, 100, 100])].concat(),
        ),
    ]);
    let (left, right) = (at(&gradient, 2, 50), at(&gradient, 97, 50));
    assert!(left[0] > 240 && left[2] < 16, "{left:?}");
    assert!(right[2] > 240 && right[0] < 16, "{right:?}");
    // Vertical lines on a white ground.
    let hatch = longs(&[VERSION, 1, 1, argb([0, 0, 0]), argb([255, 255, 255])]);
    let hatched = drawn(&[
        object(1, 0, &hatch),
        pr(
            FILL_RECTS,
            SHORT,
            &[longs(&[0, 1]), shorts(&[0, 0, 80, 80])].concat(),
        ),
    ]);
    assert_eq!(at(&hatched, 1, 4), WHITE);
    assert!((0..8).any(|x| at(&hatched, x, 4) == BLACK));
    let cleared = drawn(&[pr(CLEAR, 0, &longs(&[argb([0, 255, 0])]))]);
    assert_eq!(at(&cleared, 99, 99), GREEN);
}

#[test]
fn clips_exclude_intersect_and_reset() {
    let clip = |mode: u16, r: [f32; 4]| pr(CLIP_RECT, mode << 8, &floats(&r));
    let pixels = drawn(&[
        clip(1, [0.0, 0.0, 60.0, 60.0]),
        clip(4, [20.0, 20.0, 20.0, 20.0]),
        red_rect(0, 0, 100, 100),
        pr(RESET_CLIP, 0, &[]),
        red_rect(80, 80, 20, 20),
    ]);
    assert_eq!(at(&pixels, 10, 10), RED);
    assert_eq!(at(&pixels, 30, 30), NOTHING);
    assert_eq!(at(&pixels, 70, 70), NOTHING);
    assert_eq!(at(&pixels, 90, 90), RED);
}

#[test]
fn a_region_is_filled_as_its_nodes_say() {
    // The first rectangle without the second.
    let mut region = longs(&[VERSION, 2, 4]);
    for rect in [[0.0f32, 0.0, 60.0, 60.0], [20.0, 20.0, 20.0, 20.0]] {
        region.extend(longs(&[0x1000_0000]));
        region.extend(floats(&rect));
    }
    let pixels = drawn(&[
        object(4, 0, &region),
        pr(FILL_REGION, COLOUR, &longs(&[argb([255, 0, 0])])),
    ]);
    assert_eq!(at(&pixels, 10, 10), RED);
    assert_eq!(at(&pixels, 30, 30), NOTHING);
    assert_eq!(at(&pixels, 70, 70), NOTHING);
}

/// A 2 by 1 bitmap object, red then blue, of premultiplied ARGB.
fn bitmap() -> Vec<u8> {
    longs(&[
        VERSION,
        1,
        2,
        1,
        8,
        0x000E_200B,
        0,
        argb([255, 0, 0]),
        argb([0, 0, 255]),
    ])
}

#[test]
fn images_are_drawn_on_a_rectangle_or_three_points() {
    let source = floats(&[0.0, 0.0, 2.0, 1.0]);
    let on_rect = [longs(&[0, 2]), source.clone(), shorts(&[0, 0, 80, 40])].concat();
    let turned = [
        longs(&[0, 2]),
        source,
        longs(&[3]),
        shorts(&[100, 50, 100, 90, 60, 50]),
    ]
    .concat();
    let pixels = drawn(&[
        object(5, 0, &bitmap()),
        pr(DRAW_IMAGE, SHORT, &on_rect),
        pr(DRAW_IMAGE_POINTS, SHORT, &turned),
    ]);
    assert_eq!(at(&pixels, 2, 20), RED);
    assert_eq!(at(&pixels, 77, 20), BLUE);
    // Turned a quarter clockwise: red above, blue below.
    assert_eq!(at(&pixels, 80, 52), RED);
    assert_eq!(at(&pixels, 80, 87), BLUE);
}

#[test]
fn an_object_split_over_records_is_put_together() {
    let data = bitmap();
    let (first, rest) = data.split_at(16);
    let total = (data.len() as u32).to_le_bytes();
    let split = pr(OBJECT, 0x8000 | 5 << 8, &[&total[..], first].concat());
    let on_rect = [
        longs(&[0, 2]),
        floats(&[0.0, 0.0, 2.0, 1.0]),
        shorts(&[0, 0, 80, 40]),
    ]
    .concat();
    let pixels = drawn(&[split, object(5, 0, rest), pr(DRAW_IMAGE, SHORT, &on_rect)]);
    assert_eq!(at(&pixels, 2, 20), RED);
}

fn font(size: f32) -> Vec<u8> {
    let mut data = longs(&[VERSION]);
    data.extend(floats(&[size]));
    data.extend(longs(&[0, 0, 0, 15]));
    let name: Vec<u16> = "Liberation Sans".encode_utf16().collect();
    data.extend(words(&name));
    data
}

/// The numbers of a run of glyphs and where each lands.
type Run = (Vec<u16>, Vec<(f64, f64)>);

fn glyphs(picture: &Picture) -> Vec<Run> {
    flat(&picture.steps)
        .iter()
        .filter_map(|step| match step {
            Step::Glyphs {
                glyphs, transform, ..
            } => Some((
                glyphs.iter().map(|g| g.id.0).collect(),
                glyphs.iter().map(|g| transform.apply((g.x, g.y))).collect(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn strings_are_set_in_their_boxes_and_driver_strings_at_their_points() {
    let format = longs(&[VERSION, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let text: Vec<u16> = "H".encode_utf16().collect();
    let string = [
        longs(&[argb([0, 0, 0]), 1, 1]),
        floats(&[0.0, 0.0, 100.0, 50.0]),
        words(&text),
    ]
    .concat();
    let picture = plus_picture(&[
        object(6, 0, &font(20.0)),
        object(7, 1, &format),
        pr(DRAW_STRING, COLOUR, &string),
    ]);
    let set = glyphs(&picture);
    assert_eq!(set.len(), 1);
    // Centred: "H" is 14.443 pixels wide at 20, so it starts at 42.78, and
    // the baseline is the ascent, 18.105, down. A pixel is 0.75 points.
    let (x, y) = set[0].1[0];
    assert!((x - 42.78 * 0.75).abs() < 0.05, "{x}");
    assert!((y - 18.105 * 0.75).abs() < 0.05, "{y}");
    // Glyph numbers at the points given.
    let id = set[0].0[0];
    let mut driver = longs(&[argb([0, 0, 0]), 0, 0, 2]);
    driver.extend(words(&[id, id]));
    driver.extend(floats(&[10.0, 40.0, 60.0, 80.0]));
    let picture = plus_picture(&[
        object(6, 0, &font(20.0)),
        pr(DRIVER_STRING, COLOUR, &driver),
    ]);
    let placed = glyphs(&picture);
    assert_eq!(placed[0].0, vec![id, id]);
    assert!((placed[0].1[1].0 - 45.0).abs() < 0.01 && (placed[0].1[1].1 - 60.0).abs() < 0.01);
}

#[test]
fn unknown_records_are_skipped_and_reported() {
    let picture = plus_picture(&[pr(0x4FFF, 0, &[]), red_rect(0, 0, 10, 10)]);
    assert_eq!(picture.skipped.len(), 1);
    assert_eq!(picture.skipped[0].what, "EMF+ record 0x4fff");
    assert_eq!(at(&painted(&picture, 4.0 / 3.0), 5, 5), RED);
}
