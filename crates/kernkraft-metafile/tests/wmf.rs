// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! WMF records ([MS-WMF] 2.3), painted and looked at.

#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;

use common::*;
use kernkraft_metafile::MetafileError;
use kernkraft_scene::Step;

const SAVE: u16 = 0x001E;
const BKMODE: u16 = 0x0102;
const POLYFILL: u16 = 0x0106;
const RESTORE: u16 = 0x0127;
const PAINT_REGION: u16 = 0x012B;
const SELECT: u16 = 0x012D;
const TEXT_ALIGN: u16 = 0x012E;
const DELETE: u16 = 0x01F0;
const TEXT_COLOR: u16 = 0x0209;
const WINDOW_ORG: u16 = 0x020B;
const WINDOW_EXT: u16 = 0x020C;
const LINE_TO: u16 = 0x0213;
const MOVE_TO: u16 = 0x0214;
const OFFSET_CLIP: u16 = 0x0220;
const PEN: u16 = 0x02FA;
const FONT: u16 = 0x02FB;
const BRUSH: u16 = 0x02FC;
const POLYGON: u16 = 0x0324;
const EXCLUDE_CLIP: u16 = 0x0415;
const INTERSECT_CLIP: u16 = 0x0416;
const ELLIPSE: u16 = 0x0418;
const RECTANGLE: u16 = 0x041B;
const TEXT_OUT: u16 = 0x0521;
const POLYPOLYGON: u16 = 0x0538;
const ROUND_RECT: u16 = 0x061C;
const PAT_BLT: u16 = 0x061D;
const REGION: u16 = 0x06FF;
const PIE: u16 = 0x081A;
const DIB_BIT_BLT: u16 = 0x0940;
const EXT_TEXT_OUT: u16 = 0x0A32;
const DIB_STRETCH: u16 = 0x0B41;
const DIB_TO_DEV: u16 = 0x0D33;
const STRETCH_DIB: u16 = 0x0F43;

fn brush(colour: [u8; 3]) -> Vec<u8> {
    let mut data = words(&[0]);
    data.extend([colour[0], colour[1], colour[2], 0]);
    data.extend(words(&[0]));
    meta(BRUSH, &data)
}

fn pen(style: u16, width: i16, colour: [u8; 3]) -> Vec<u8> {
    let mut data = words(&[style]);
    data.extend(shorts(&[width, 0]));
    data.extend([colour[0], colour[1], colour[2], 0]);
    meta(PEN, &data)
}

fn select(handle: u16) -> Vec<u8> {
    meta(SELECT, &words(&[handle]))
}

/// A red brush and no pen, selected: handles 0 and 1.
fn red_fill() -> Vec<Vec<u8>> {
    vec![
        brush([255, 0, 0]),
        pen(5, 0, [0, 0, 0]),
        select(0),
        select(1),
    ]
}

fn with(mut records: Vec<Vec<u8>>, more: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    records.extend(more);
    records
}

fn rectangle(left: i16, top: i16, right: i16, bottom: i16) -> Vec<u8> {
    meta(RECTANGLE, &shorts(&[bottom, right, top, left]))
}

#[test]
fn a_rectangle_takes_the_brush_and_the_picture_its_placeable_size() {
    let file = wmf(
        100,
        80,
        2,
        &with(red_fill(), vec![rectangle(10, 20, 60, 70)]),
    );
    let picture = draw(&file).unwrap();
    assert_eq!((picture.width, picture.height), (100.0, 80.0));
    let pixels = painted(&picture, 1.0);
    assert_eq!(at(&pixels, 35, 45), RED);
    assert_eq!(at(&pixels, 5, 5), NOTHING);
    assert_eq!(at(&pixels, 65, 45), NOTHING);
    assert!(picture.skipped.is_empty());
}

#[test]
fn the_window_maps_onto_the_picture() {
    let records = with(
        red_fill(),
        vec![
            meta(WINDOW_ORG, &shorts(&[100, 100])),
            meta(WINDOW_EXT, &shorts(&[200, 200])),
            rectangle(100, 100, 200, 200),
        ],
    );
    let pixels = painted(&draw(&wmf(100, 100, 2, &records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 25, 25), RED);
    assert_eq!(at(&pixels, 75, 75), NOTHING);
}

#[test]
fn a_plain_metafile_takes_its_size_from_its_window_at_96_to_the_inch() {
    let records = with(
        red_fill(),
        vec![
            meta(WINDOW_EXT, &shorts(&[400, 200])),
            rectangle(0, 0, 100, 200),
        ],
    );
    let picture = draw(&plain_wmf(2, &records)).unwrap();
    assert_eq!((picture.width, picture.height), (150.0, 300.0));
    assert!(matches!(
        draw(&plain_wmf(2, &red_fill())),
        Err(MetafileError::NoExtent)
    ));
}

#[test]
fn polygons_fill_by_their_mode() {
    // Two squares, one inside the other, wound the same way.
    let squares = shorts(&[
        2, 4, 4, // two polygons of four points
        10, 10, 90, 10, 90, 90, 10, 90, //
        30, 30, 70, 30, 70, 70, 30, 70,
    ]);
    for (mode, middle) in [(1u16, NOTHING), (2, RED)] {
        let records = with(
            red_fill(),
            vec![meta(POLYFILL, &words(&[mode])), meta(POLYPOLYGON, &squares)],
        );
        let pixels = painted(&draw(&wmf(100, 100, 2, &records)).unwrap(), 1.0);
        assert_eq!(at(&pixels, 50, 50), middle);
        assert_eq!(at(&pixels, 20, 50), RED);
    }
    let triangle = shorts(&[3, 0, 0, 100, 0, 0, 100]);
    let records = with(red_fill(), vec![meta(POLYGON, &triangle)]);
    let pixels = painted(&draw(&wmf(100, 100, 2, &records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 20, 20), RED);
    assert_eq!(at(&pixels, 80, 80), NOTHING);
}

#[test]
fn a_line_takes_the_pen() {
    let records = vec![
        pen(0, 6, [0, 0, 255]),
        select(0),
        meta(MOVE_TO, &shorts(&[50, 10])),
        meta(LINE_TO, &shorts(&[50, 90])),
    ];
    let pixels = painted(&draw(&wmf(100, 100, 1, &records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 50, 50), BLUE);
    assert_eq!(at(&pixels, 50, 60), NOTHING);
}

#[test]
fn round_shapes_stay_inside_their_boxes() {
    let records = with(red_fill(), vec![meta(ELLIPSE, &shorts(&[100, 100, 0, 0]))]);
    let pixels = painted(&draw(&wmf(100, 100, 2, &records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 50, 50), RED);
    assert_eq!(at(&pixels, 3, 3), NOTHING);
    let records = with(
        red_fill(),
        vec![meta(ROUND_RECT, &shorts(&[40, 40, 100, 100, 0, 0]))],
    );
    let pixels = painted(&draw(&wmf(100, 100, 2, &records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 50, 1), RED);
    assert_eq!(at(&pixels, 2, 2), NOTHING);
}

#[test]
fn a_pie_runs_anticlockwise_from_its_start_to_its_end() {
    // From east to north: the upper right quarter.
    let records = with(
        red_fill(),
        vec![meta(PIE, &shorts(&[0, 50, 50, 100, 100, 100, 0, 0]))],
    );
    let pixels = painted(&draw(&wmf(100, 100, 2, &records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 70, 30), RED);
    assert_eq!(at(&pixels, 30, 30), NOTHING);
    assert_eq!(at(&pixels, 70, 70), NOTHING);
}

#[test]
fn clip_rectangles_narrow_cut_move_and_come_back() {
    let records = with(
        red_fill(),
        vec![
            meta(SAVE, &[]),
            meta(INTERSECT_CLIP, &shorts(&[60, 60, 0, 0])),
            meta(EXCLUDE_CLIP, &shorts(&[40, 40, 20, 20])),
            meta(OFFSET_CLIP, &shorts(&[10, 10])),
            rectangle(0, 0, 100, 100),
            meta(RESTORE, &shorts(&[-1])),
            rectangle(80, 80, 100, 100),
        ],
    );
    let pixels = painted(&draw(&wmf(100, 100, 2, &records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 15, 15), RED);
    assert_eq!(at(&pixels, 5, 5), NOTHING);
    assert_eq!(at(&pixels, 40, 40), NOTHING);
    assert_eq!(at(&pixels, 65, 65), RED);
    assert_eq!(at(&pixels, 75, 75), NOTHING);
    assert_eq!(at(&pixels, 90, 90), RED);
}

#[test]
fn a_region_is_painted_with_the_brush() {
    // One scan: rows 10 to 40, columns 20 to 60.
    let region = shorts(&[0, 6, 0, 0, 32, 1, 2, 20, 10, 60, 40, 2, 10, 40, 20, 60, 2]);
    let records = vec![
        brush([255, 0, 0]),
        meta(REGION, &region),
        select(0),
        meta(PAINT_REGION, &words(&[1])),
    ];
    let pixels = painted(&draw(&wmf(100, 100, 2, &records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 40, 25), RED);
    assert_eq!(at(&pixels, 10, 25), NOTHING);
    assert_eq!(at(&pixels, 40, 50), NOTHING);
}

#[test]
fn a_pattern_blt_fills_with_the_brush_or_black_or_white() {
    let records = with(
        red_fill(),
        vec![
            meta(
                PAT_BLT,
                &[&0x00F0_0021u32.to_le_bytes()[..], &shorts(&[50, 100, 0, 0])].concat(),
            ),
            meta(
                PAT_BLT,
                &[
                    &0x0000_0042u32.to_le_bytes()[..],
                    &shorts(&[50, 100, 50, 0]),
                ]
                .concat(),
            ),
        ],
    );
    let pixels = painted(&draw(&wmf(100, 100, 2, &records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 50, 25), RED);
    assert_eq!(at(&pixels, 50, 75), BLACK);
}

#[test]
fn a_blit_record_without_a_bitmap_fills_with_the_brush() {
    let copy = 0x00F0_0021u32.to_le_bytes();
    // Source, a reserved word, then height, width and corner.
    let blt = [&copy[..], &shorts(&[0, 0, 0, 40, 40, 10, 10])].concat();
    let stretch = [&copy[..], &shorts(&[0, 0, 0, 0, 0, 40, 40, 50, 50])].concat();
    let records = with(
        red_fill(),
        vec![meta(DIB_BIT_BLT, &blt), meta(DIB_STRETCH, &stretch)],
    );
    let picture = draw(&wmf(100, 100, 2, &records)).unwrap();
    let pixels = painted(&picture, 1.0);
    assert_eq!(at(&pixels, 30, 30), RED);
    assert_eq!(at(&pixels, 70, 70), RED);
    assert!(picture.skipped.is_empty());
}

/// A 2 by 2 bitmap of 24 bits, stored from its bottom row: blue and green
/// below, the two colours given above.
fn dib(top: [[u8; 3]; 2], bottom: [[u8; 3]; 2]) -> Vec<u8> {
    let mut data = longs(&[40, 2, 2]);
    data.extend(words(&[1, 24]));
    data.extend(longs(&[0, 16, 0, 0, 0, 0]));
    for row in [bottom, top] {
        for [r, g, b] in row {
            data.extend([b, g, r]);
        }
        data.extend([0, 0]);
    }
    data
}

fn quarters() -> Vec<u8> {
    dib([[255, 0, 0], [255, 255, 255]], [[0, 0, 255], [0, 255, 0]])
}

fn assert_quarters(records: &[Vec<u8>]) {
    let pixels = painted(&draw(&wmf(40, 40, 0, records)).unwrap(), 1.0);
    assert_eq!(at(&pixels, 2, 2), RED);
    assert_eq!(at(&pixels, 37, 2), WHITE);
    assert_eq!(at(&pixels, 2, 37), BLUE);
    assert_eq!(at(&pixels, 37, 37), GREEN);
}

#[test]
fn bitmaps_are_drawn_from_every_bitmap_record() {
    let copy = 0x00CC_0020u32.to_le_bytes();
    let whole = shorts(&[2, 2, 0, 0, 40, 40, 0, 0]);
    let stretch_dib = [&copy[..], &words(&[0]), &whole, &quarters()].concat();
    assert_quarters(&[meta(STRETCH_DIB, &stretch_dib)]);
    let stretch = [&copy[..], &whole, &quarters()].concat();
    assert_quarters(&[meta(DIB_STRETCH, &stretch)]);
    // Unstretched records draw one unit a pixel.
    let blt = [&copy[..], &shorts(&[0, 0, 2, 2, 10, 10]), &quarters()].concat();
    let picture = draw(&wmf(40, 40, 0, &[meta(DIB_BIT_BLT, &blt)])).unwrap();
    assert_eq!(at(&painted(&picture, 1.0), 10, 10), RED);
    let to_dev = [&shorts(&[0, 2, 0, 0, 0, 2, 2, 10, 10])[..], &quarters()].concat();
    let picture = draw(&wmf(40, 40, 0, &[meta(DIB_TO_DEV, &to_dev)])).unwrap();
    assert_eq!(at(&painted(&picture, 1.0), 11, 11), GREEN);
}

#[test]
fn a_mask_and_a_picture_painted_over_it_leave_the_masked_part_clear() {
    // The mask is black where the picture shows; the picture is black where
    // it does not.
    let black = [0, 0, 0];
    let white = [255, 255, 255];
    let mask = dib([black, white], [black, white]);
    let image = dib([[255, 0, 0], black], [[255, 0, 0], black]);
    let record = |rop: u32, bitmap: &[u8]| {
        let data = [
            &rop.to_le_bytes()[..],
            &shorts(&[2, 2, 0, 0, 40, 40, 0, 0]),
            bitmap,
        ]
        .concat();
        meta(DIB_STRETCH, &data)
    };
    let records = [record(0x0088_00C6, &mask), record(0x00EE_0086, &image)];
    let picture = draw(&wmf(40, 40, 0, &records)).unwrap();
    let pixels = painted(&picture, 1.0);
    assert_eq!(at(&pixels, 2, 2), RED);
    assert_eq!(at(&pixels, 37, 2), NOTHING);
    assert!(picture.skipped.is_empty());
}

fn font(height: i16) -> Vec<u8> {
    let mut data = shorts(&[height, 0, 0, 0, 400]);
    data.extend([0; 8]);
    let mut name = [0u8; 32];
    name[..15].copy_from_slice(b"Liberation Sans");
    data.extend(name);
    meta(FONT, &data)
}

/// Of each run of glyphs, where each lands across and the line down.
fn glyph_runs(records: &[Vec<u8>]) -> Vec<(Vec<f64>, f64)> {
    let picture = draw(&wmf(200, 100, 2, records)).unwrap();
    flat(&picture.steps)
        .iter()
        .filter_map(|step| match step {
            Step::Glyphs {
                glyphs, transform, ..
            } => Some((
                glyphs
                    .iter()
                    .map(|g| transform.apply((g.x, g.y)).0)
                    .collect(),
                transform.apply((glyphs[0].x, glyphs[0].y)).1,
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn text_is_set_in_its_font_at_its_place() {
    let text = |align: u16| {
        let mut data = words(&[2]);
        data.extend(b"HH");
        data.extend(shorts(&[60, 100]));
        glyph_runs(&[
            font(-20),
            select(0),
            meta(TEXT_ALIGN, &words(&[align])),
            meta(TEXT_COLOR, &[255, 0, 0, 0]),
            meta(BKMODE, &words(&[1])),
            meta(TEXT_OUT, &data),
        ])
    };
    // "H" of Liberation Sans is 1479 of 2048 units wide, so at 20 it is
    // 14.443; the face's ascent is 1854 units, so from the top the baseline
    // is 18.105 lower.
    let left = text(0);
    assert_eq!(left.len(), 1);
    assert!((left[0].0[1] - left[0].0[0] - 14.443).abs() < 0.01);
    assert!((left[0].0[0] - 100.0).abs() < 0.01 && (left[0].1 - 78.105).abs() < 0.01);
    let centre = text(6 | 24);
    assert!((centre[0].0[0] - (100.0 - 14.443)).abs() < 0.01);
    assert!((centre[0].1 - 60.0).abs() < 0.01);
}

#[test]
fn ext_text_out_places_letters_where_it_says() {
    let mut data = shorts(&[50, 10]);
    data.extend(words(&[3, 0]));
    data.extend(b"abc\0");
    data.extend(shorts(&[30, 40, 50]));
    let runs = glyph_runs(&[font(-20), select(0), meta(EXT_TEXT_OUT, &data)]);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].0, vec![10.0, 40.0, 80.0]);
}

#[test]
fn making_more_objects_than_declared_is_an_error_and_deleting_frees_a_place() {
    let two = [brush([1, 2, 3]), brush([1, 2, 3])];
    assert!(matches!(
        draw(&wmf(10, 10, 1, &two)),
        Err(MetafileError::ObjectTable)
    ));
    let freed = [
        brush([1, 2, 3]),
        meta(DELETE, &words(&[0])),
        brush([1, 2, 3]),
    ];
    assert!(draw(&wmf(10, 10, 1, &freed)).is_ok());
}

#[test]
fn unknown_records_are_skipped_and_reported() {
    let records = with(
        red_fill(),
        vec![
            meta(0x0999, &[0, 0]),
            meta(0x0999, &[0, 0]),
            rectangle(0, 0, 10, 10),
        ],
    );
    let picture = draw(&wmf(10, 10, 2, &records)).unwrap();
    assert_eq!(picture.skipped.len(), 1);
    assert_eq!(picture.skipped[0].what, "WMF record 0x0999");
    assert_eq!(picture.skipped[0].count, 2);
    assert_eq!(at(&painted(&picture, 1.0), 5, 5), RED);
}

#[test]
fn a_compressed_metafile_is_unpacked() {
    let file = wmf(
        100,
        80,
        2,
        &with(red_fill(), vec![rectangle(0, 0, 100, 80)]),
    );
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    packed.write_all(&file).unwrap();
    let picture = draw(&packed.finish().unwrap()).unwrap();
    assert_eq!(at(&painted(&picture, 1.0), 50, 40), RED);
}

#[test]
fn symbol_text_without_the_symbol_font_shows_the_same_characters() {
    let mut data = shorts(&[-20, 0, 0, 0, 400]);
    data.extend([0, 0, 0, 2, 0, 0, 0, 0]);
    let mut name = [0u8; 32];
    name[..6].copy_from_slice(b"Symbol");
    data.extend(name);
    let mut text = words(&[4]);
    // Alpha, beta, the summation sign and "less than or equal".
    text.extend([b'a', b'b', 0xE5, 0xA3]);
    text.extend(shorts(&[50, 10]));
    let records = [meta(FONT, &data), select(0), meta(TEXT_OUT, &text)];
    let picture = draw(&wmf(100, 100, 1, &records)).unwrap();
    let ids: Vec<u16> = flat(&picture.steps)
        .iter()
        .flat_map(|step| match step {
            Step::Glyphs { glyphs, .. } => glyphs.iter().map(|g| g.id.0).collect(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(ids.len(), 4);
    assert!(ids.iter().all(|&id| id != 0), "{ids:?}");
    assert_eq!(
        picture.skipped[0].what,
        "the Symbol font, its characters drawn from another font"
    );
}
