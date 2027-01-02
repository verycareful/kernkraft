// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! EMF records ([MS-EMF] 2.3), painted a pixel of the device to a pixel.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kernkraft_metafile::{MetafileError, Picture};
use kernkraft_scene::{Pixels, Step};

const POLYGON: u32 = 3;
const BEZIER: u32 = 2;
const WINDOW_EXT: u32 = 9;
const WINDOW_ORG: u32 = 10;
const VIEWPORT_EXT: u32 = 11;
const VIEWPORT_ORG: u32 = 12;
const MAP_MODE: u32 = 17;
const BK_MODE: u32 = 18;
const TEXT_ALIGN: u32 = 22;
const MOVE_TO: u32 = 27;
const EXCLUDE: u32 = 29;
const INTERSECT: u32 = 30;
const SAVE: u32 = 33;
const RESTORE: u32 = 34;
const WORLD: u32 = 35;
const MODIFY_WORLD: u32 = 36;
const SELECT: u32 = 37;
const PEN: u32 = 38;
const BRUSH: u32 = 39;
const ANGLE_ARC: u32 = 41;
const RECTANGLE: u32 = 43;
const LINE_TO: u32 = 54;
const ARC_TO: u32 = 55;
const BEGIN_PATH: u32 = 59;
const END_PATH: u32 = 60;
const CLOSE_FIGURE: u32 = 61;
const FILL_PATH: u32 = 62;
const CLIP_PATH: u32 = 67;
const FILL_REGION: u32 = 71;
const CLIP_REGION: u32 = 75;
const BIT_BLT: u32 = 76;
const STRETCH_DIB: u32 = 81;
const FONT: u32 = 82;
const TEXT_OUT_W: u32 = 84;
const POLYGON16: u32 = 86;
const POLY_POLYGON16: u32 = 91;
const POLY_DRAW16: u32 = 92;
const EXT_PEN: u32 = 95;
const SMALL_TEXT: u32 = 108;
const ALPHA_BLEND: u32 = 114;
const GRADIENT: u32 = 118;

/// The stock black brush and null pen.
const STOCK_BLACK_BRUSH: u32 = 0x8000_0004;
const STOCK_NULL_PEN: u32 = 0x8000_0008;

fn colour(rgb: [u8; 3]) -> i32 {
    i32::from_le_bytes([rgb[0], rgb[1], rgb[2], 0])
}

fn brush(handle: i32, rgb: [u8; 3]) -> Vec<u8> {
    emr(BRUSH, &longs(&[handle, 0, colour(rgb), 0]))
}

fn select(handle: u32) -> Vec<u8> {
    emr(SELECT, &handle.to_le_bytes())
}

/// A red brush and no pen.
fn red_fill(more: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut records = vec![brush(1, [255, 0, 0]), select(1), select(STOCK_NULL_PEN)];
    records.extend(more);
    records
}

fn rectangle(left: i32, top: i32, right: i32, bottom: i32) -> Vec<u8> {
    emr(RECTANGLE, &longs(&[left, top, right, bottom]))
}

fn picture(records: &[Vec<u8>]) -> Picture {
    draw(&emf(100, 100, records)).unwrap()
}

fn pixels(records: &[Vec<u8>]) -> Pixels {
    painted(&picture(records), 4.0 / 3.0)
}

#[test]
fn the_frame_gives_the_size_and_a_rectangle_takes_the_brush() {
    let picture = picture(&red_fill(vec![rectangle(10, 20, 60, 70)]));
    assert!((picture.width - 75.0).abs() < 0.05 && (picture.height - 75.0).abs() < 0.05);
    let pixels = painted(&picture, 4.0 / 3.0);
    assert_eq!(at(&pixels, 35, 45), RED);
    assert_eq!(at(&pixels, 5, 5), NOTHING);
    assert!(picture.skipped.is_empty());
}

#[test]
fn world_transforms_apply_and_compose_on_either_side() {
    let xform = |m: [f32; 6]| floats(&m);
    let set = emr(WORLD, &xform([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]));
    let modify = |m: [f32; 6], mode: u32| {
        emr(
            MODIFY_WORLD,
            &[xform(m), mode.to_le_bytes().to_vec()].concat(),
        )
    };
    let moved = [1.0, 0.0, 0.0, 1.0, 10.0, 0.0];
    // Left multiplied, the move comes before the doubling: 20 pixels.
    let left = pixels(&red_fill(vec![
        set.clone(),
        modify(moved, 2),
        rectangle(0, 0, 10, 10),
    ]));
    assert_eq!(at(&left, 30, 10), RED);
    assert_eq!(at(&left, 15, 10), NOTHING);
    // Right multiplied, after it: 10 pixels.
    let right = pixels(&red_fill(vec![
        set,
        modify(moved, 3),
        rectangle(0, 0, 10, 10),
    ]));
    assert_eq!(at(&right, 15, 10), RED);
    assert_eq!(at(&right, 35, 10), NOTHING);
}

#[test]
fn mapping_modes_scale_and_turn_the_axes() {
    let pair = |kind, x, y| emr(kind, &longs(&[x, y]));
    let aniso = pixels(&red_fill(vec![
        emr(MAP_MODE, &longs(&[8])),
        pair(WINDOW_ORG, 100, 100),
        pair(WINDOW_EXT, 200, 200),
        pair(VIEWPORT_ORG, 50, 0),
        pair(VIEWPORT_EXT, 50, 50),
        rectangle(100, 100, 200, 200),
    ]));
    assert_eq!(at(&aniso, 60, 10), RED);
    assert_eq!(at(&aniso, 40, 10), NOTHING);
    // A tenth of a millimetre a unit, `y` upwards: 254 units are 96 pixels.
    let metric = pixels(&red_fill(vec![
        emr(MAP_MODE, &longs(&[2])),
        pair(VIEWPORT_ORG, 0, 100),
        rectangle(0, 0, 127, 127),
    ]));
    assert_eq!(at(&metric, 20, 80), RED);
    assert_eq!(at(&metric, 20, 40), NOTHING);
}

#[test]
fn polygons_of_both_widths_and_poly_draw_are_drawn() {
    let bounds = longs(&[0, 0, 99, 99]);
    let wide = [bounds.clone(), longs(&[3, 0, 0, 50, 0, 0, 50])].concat();
    let narrow = [
        bounds.clone(),
        longs(&[3]),
        shorts(&[50, 50, 99, 50, 50, 99]),
    ]
    .concat();
    let many = [
        bounds.clone(),
        longs(&[1, 3, 3]),
        shorts(&[60, 0, 99, 0, 60, 39]),
    ]
    .concat();
    let drawn = [
        bounds,
        longs(&[4]),
        shorts(&[0, 60, 40, 60, 40, 99, 0, 99]),
        vec![6, 2, 2, 3],
    ]
    .concat();
    let pixels = pixels(&red_fill(vec![
        emr(POLYGON, &wide),
        emr(POLYGON16, &narrow),
        emr(POLY_POLYGON16, &many),
        emr(BEGIN_PATH, &[]),
        emr(POLY_DRAW16, &drawn),
        emr(END_PATH, &[]),
        emr(FILL_PATH, &longs(&[0, 0, 99, 99])),
    ]));
    for (x, y) in [(10, 10), (60, 60), (70, 10), (20, 80)] {
        assert_eq!(at(&pixels, x, y), RED, "at {x}, {y}");
    }
    assert_eq!(at(&pixels, 40, 40), NOTHING);
}

#[test]
fn curves_and_lines_take_the_pen() {
    let blue_pen = emr(PEN, &longs(&[2, 0, 6, 0, colour([0, 0, 255])]));
    let curve = [
        longs(&[0, 0, 99, 99, 4]),
        longs(&[10, 50, 30, 50, 60, 50, 90, 50]),
    ]
    .concat();
    let straight = pixels(&[blue_pen.clone(), select(2), emr(BEZIER, &curve)]);
    assert_eq!(at(&straight, 50, 50), BLUE);
    let lines = pixels(&[
        blue_pen,
        select(2),
        emr(MOVE_TO, &longs(&[10, 20])),
        emr(LINE_TO, &longs(&[90, 20])),
    ]);
    assert_eq!(at(&lines, 50, 20), BLUE);
    assert_eq!(at(&lines, 50, 30), NOTHING);
    // A cosmetic pen of an extended pen is a pixel wide whatever it says.
    let cosmetic = [
        longs(&[3, 0, 0, 0, 0]),
        longs(&[0, 40, 0, colour([0, 0, 255]), 0, 0]),
    ]
    .concat();
    let thin = picture(&[
        emr(EXT_PEN, &cosmetic),
        select(3),
        emr(MOVE_TO, &longs(&[10, 20])),
        emr(LINE_TO, &longs(&[90, 20])),
    ]);
    let pixels = painted(&thin, 4.0 / 3.0);
    assert_eq!(at(&pixels, 50, 25), NOTHING);
    assert_ne!(at(&pixels, 50, 20), NOTHING);
}

#[test]
fn arcs_move_the_position_along() {
    let pen = emr(PEN, &longs(&[2, 0, 4, 0, colour([0, 0, 255])]));
    // From east to north round the circle of radius 40 at (50, 50), then a
    // line to the centre.
    let arc = emr(ARC_TO, &longs(&[10, 10, 90, 90, 90, 50, 50, 10]));
    let pixels = pixels(&[
        pen,
        select(2),
        emr(MOVE_TO, &longs(&[90, 50])),
        arc,
        emr(LINE_TO, &longs(&[50, 50])),
    ]);
    assert_eq!(at(&pixels, 78, 21), BLUE);
    assert_eq!(at(&pixels, 50, 30), BLUE);
    assert_eq!(at(&pixels, 21, 50), NOTHING);
    let angle = [longs(&[50, 50, 40]), floats(&[0.0, 90.0])].concat();
    let turned = painted(
        &picture(&[
            emr(PEN, &longs(&[2, 0, 4, 0, colour([0, 0, 255])])),
            select(2),
            emr(MOVE_TO, &longs(&[90, 50])),
            emr(ANGLE_ARC, &angle),
        ]),
        4.0 / 3.0,
    );
    assert_eq!(at(&turned, 78, 21), BLUE);
}

#[test]
fn a_path_clips_and_a_saved_state_brings_the_clip_back() {
    let pixels = pixels(&red_fill(vec![
        emr(SAVE, &[]),
        emr(BEGIN_PATH, &[]),
        emr(MOVE_TO, &longs(&[0, 0])),
        emr(LINE_TO, &longs(&[50, 0])),
        emr(LINE_TO, &longs(&[50, 50])),
        emr(LINE_TO, &longs(&[0, 50])),
        emr(CLOSE_FIGURE, &[]),
        emr(END_PATH, &[]),
        emr(CLIP_PATH, &longs(&[5])),
        rectangle(0, 0, 100, 100),
        emr(RESTORE, &longs(&[-1])),
        rectangle(80, 80, 100, 100),
    ]));
    assert_eq!(at(&pixels, 25, 25), RED);
    assert_eq!(at(&pixels, 75, 25), NOTHING);
    assert_eq!(at(&pixels, 90, 90), RED);
}

/// `RegionData` of boxes ([MS-EMF] 2.2.24).
fn region(boxes: &[[i32; 4]]) -> Vec<u8> {
    let mut data = longs(&[32, 1, boxes.len() as i32, 16 * boxes.len() as i32]);
    data.extend(longs(&[0, 0, 100, 100]));
    for b in boxes {
        data.extend(longs(b));
    }
    data
}

#[test]
fn clips_cut_and_regions_fill_and_clip() {
    let cut = pixels(&red_fill(vec![
        emr(INTERSECT, &longs(&[0, 0, 80, 80])),
        emr(EXCLUDE, &longs(&[20, 20, 40, 40])),
        rectangle(0, 0, 100, 100),
    ]));
    assert_eq!(at(&cut, 10, 10), RED);
    assert_eq!(at(&cut, 30, 30), NOTHING);
    assert_eq!(at(&cut, 90, 90), NOTHING);
    let two = region(&[[0, 0, 10, 10], [50, 50, 60, 60]]);
    let filled = [longs(&[0, 0, 0, 0, two.len() as i32, 1]), two.clone()].concat();
    let fill = pixels(&[brush(1, [255, 0, 0]), emr(FILL_REGION, &filled)]);
    assert_eq!(at(&fill, 55, 55), RED);
    assert_eq!(at(&fill, 30, 30), NOTHING);
    let select_region = [longs(&[two.len() as i32, 5]), two].concat();
    let reset = emr(CLIP_REGION, &longs(&[0, 5]));
    let clipped = pixels(&red_fill(vec![
        emr(CLIP_REGION, &select_region),
        rectangle(0, 0, 100, 100),
        reset,
        rectangle(90, 0, 100, 10),
    ]));
    assert_eq!(at(&clipped, 5, 5), RED);
    assert_eq!(at(&clipped, 30, 30), NOTHING);
    assert_eq!(at(&clipped, 95, 5), RED);
}

#[test]
fn a_gradient_fill_runs_between_its_vertices() {
    let mut data = longs(&[0, 0, 99, 99, 2, 1, 0]);
    let vertex = |x: i32, y: i32, rgb: [u16; 3]| {
        [longs(&[x, y]), words(&[rgb[0], rgb[1], rgb[2], 0])].concat()
    };
    data.extend(vertex(0, 0, [0xFF00, 0, 0]));
    data.extend(vertex(100, 100, [0, 0, 0xFF00]));
    data.extend(longs(&[0, 1]));
    let pixels = pixels(&[emr(GRADIENT, &data)]);
    let (left, right) = (at(&pixels, 2, 50), at(&pixels, 97, 50));
    assert!(left[0] > 240 && left[2] < 16, "{left:?}");
    assert!(right[2] > 240 && right[0] < 16, "{right:?}");
}

/// A header of a bitmap stored from the bottom row.
fn info(width: i32, height: i32, bits: u16) -> Vec<u8> {
    let mut data = longs(&[40, width, height]);
    data.extend(words(&[1, bits]));
    data.extend(longs(&[0, 0, 0, 0, 0, 0]));
    data
}

/// `EMR_STRETCHDIBITS` of a whole bitmap onto `dest`.
fn stretch(dest: [i32; 4], size: [i32; 2], header: &[u8], bits: &[u8]) -> Vec<u8> {
    let [x, y, w, h] = dest;
    let mut data = longs(&[0, 0, 0, 0, x, y, 0, 0, size[0], size[1]]);
    let at = 80;
    data.extend(longs(&[at, header.len() as i32, at + header.len() as i32]));
    data.extend(longs(&[bits.len() as i32, 0, 0x00CC_0020, w, h]));
    data.extend_from_slice(header);
    data.extend_from_slice(bits);
    emr(STRETCH_DIB, &data)
}

#[test]
fn bitmaps_and_blits_draw() {
    // One red pixel above one blue.
    let bits = [255, 0, 0, 0, 0, 0, 255, 0];
    let pixels_drawn = pixels(&[stretch([0, 0, 40, 40], [1, 2], &info(1, 2, 24), &bits)]);
    assert_eq!(at(&pixels_drawn, 20, 2), RED);
    assert_eq!(at(&pixels_drawn, 20, 37), BLUE);
    // A pattern copy needs no bitmap.
    let mut blt = longs(&[0, 0, 0, 0, 50, 50, 20, 20]);
    blt.extend(0x00F0_0021u32.to_le_bytes());
    blt.extend(longs(&[0, 0]));
    blt.extend(floats(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
    blt.extend(longs(&[0, 0, 0, 0, 0, 0]));
    let filled = pixels(&red_fill(vec![emr(BIT_BLT, &blt)]));
    assert_eq!(at(&filled, 60, 60), RED);
}

#[test]
fn an_alpha_blend_takes_premultiplied_pixels() {
    // Red at half opacity, its colour already multiplied: 128 of 255.
    let bits = [0, 0, 128, 128];
    let header = info(1, 1, 32);
    let mut data = longs(&[0, 0, 0, 0, 0, 0, 40, 40]);
    data.extend([0, 0, 255, 1]);
    data.extend(longs(&[0, 0]));
    data.extend(floats(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
    let at_bitmap = 108;
    data.extend(longs(&[0, 0, at_bitmap, 40, at_bitmap + 40, 4, 1, 1]));
    data.extend(&header);
    data.extend(bits);
    let pixels = pixels(&[emr(ALPHA_BLEND, &data)]);
    assert_eq!(at(&pixels, 20, 20), [128, 0, 0, 128]);
}

#[test]
fn stock_objects_are_selected_by_their_handles() {
    let pixels = pixels(&[
        select(STOCK_BLACK_BRUSH),
        select(STOCK_NULL_PEN),
        rectangle(0, 0, 50, 50),
    ]);
    assert_eq!(at(&pixels, 25, 25), BLACK);
}

fn font(handle: i32, height: i32) -> Vec<u8> {
    let mut data = longs(&[handle, height, 0, 0, 0, 400]);
    data.extend([0; 8]);
    let mut name: Vec<u16> = "Liberation Sans".encode_utf16().collect();
    name.resize(32, 0);
    data.extend(words(&name));
    emr(FONT, &data)
}

/// `EMR_EXTTEXTOUTW` at `(x, y)` with the advances given.
fn text_out(x: i32, y: i32, units: &[u16], options: i32, advances: &[i32]) -> Vec<u8> {
    let mut data = longs(&[0, 0, 0, 0, 1]);
    data.extend(floats(&[1.0, 1.0]));
    let at_string = 76;
    let at_advances = at_string + (units.len() as i32 * 2 + 3) / 4 * 4;
    data.extend(longs(&[x, y, units.len() as i32, at_string, options]));
    data.extend(longs(&[0, 0, 0, 0, at_advances]));
    let mut string = words(units);
    string.resize(string.len().div_ceil(4) * 4, 0);
    data.extend(string);
    data.extend(longs(advances));
    emr(TEXT_OUT_W, &data)
}

/// Of each run of glyphs, their numbers and where they land across.
fn runs(picture: &Picture) -> Vec<(Vec<u16>, Vec<f64>)> {
    flat(&picture.steps)
        .iter()
        .filter_map(|step| match step {
            Step::Glyphs {
                glyphs, transform, ..
            } => Some((
                glyphs.iter().map(|g| g.id.0).collect(),
                glyphs
                    .iter()
                    .map(|g| (transform.apply((g.x, g.y)).0 * 4.0 / 3.0).round())
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn text_takes_its_advances_and_glyph_numbers_their_font() {
    let text: Vec<u16> = "HHH".encode_utf16().collect();
    let set = picture(&[
        font(4, -20),
        select(4),
        emr(BK_MODE, &longs(&[1])),
        text_out(10, 50, &text, 0, &[30, 40, 50]),
    ]);
    let letters = runs(&set);
    assert_eq!(letters.len(), 1);
    assert_eq!(letters[0].1, vec![10.0, 40.0, 80.0]);
    // The same glyphs asked for by number.
    let numbered = picture(&[
        font(4, -20),
        select(4),
        emr(BK_MODE, &longs(&[1])),
        text_out(10, 50, &letters[0].0, 0x10, &[30, 40, 50]),
    ]);
    assert_eq!(runs(&numbered), letters);
    assert!(numbered.skipped.is_empty());
}

#[test]
fn opaque_text_fills_its_cell_and_small_text_is_read() {
    let mut small = longs(&[10, 20, 2, 0x300, 1]);
    small.extend(floats(&[1.0, 1.0]));
    small.extend(b"HH\0\0");
    let set = picture(&[
        font(4, -20),
        select(4),
        emr(TEXT_ALIGN, &longs(&[0])),
        emr(SMALL_TEXT, &small),
    ]);
    assert_eq!(runs(&set).len(), 1);
    // The background is white until it is made transparent.
    let pixels = painted(&set, 4.0 / 3.0);
    assert_eq!(at(&pixels, 11, 22), WHITE);
}

#[test]
fn an_object_past_the_table_is_an_error() {
    assert!(matches!(
        draw(&emf(10, 10, &[brush(16, [0, 0, 0])])),
        Err(MetafileError::ObjectTable)
    ));
}

#[test]
fn unknown_records_are_skipped_and_reported() {
    let picture = picture(&red_fill(vec![
        emr(0x999, &longs(&[1])),
        rectangle(0, 0, 50, 50),
    ]));
    assert_eq!(picture.skipped.len(), 1);
    assert_eq!(picture.skipped[0].what, "EMF record 0x999");
    assert_eq!(at(&painted(&picture, 4.0 / 3.0), 25, 25), RED);
}
