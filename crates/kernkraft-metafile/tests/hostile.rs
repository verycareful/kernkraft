// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Cut, altered and oversized pictures: an error or a picture, never a
//! panic, a hang or runaway memory.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kernkraft_fs::NoProgress;
use kernkraft_metafile::{read, Limits, MetafileError};
use kernkraft_scene::{Layer, LayerId, Pixels};

/// A font, brush, pen, shapes, text, a clip and a bitmap, as WMF.
fn wmf_sample() -> Vec<u8> {
    let mut dib = longs(&[40, 2, 2]);
    dib.extend(words(&[1, 8]));
    dib.extend(longs(&[1, 8, 0, 0, 2, 0]));
    dib.extend([0, 0, 255, 0, 255, 0, 0, 0]);
    dib.extend([2, 0, 0, 0, 0, 2, 0, 0, 0, 1]);
    let stretch = [
        &0x00CC_0020u32.to_le_bytes()[..],
        &shorts(&[2, 2, 0, 0, 20, 20, 0, 0]),
        &dib,
    ]
    .concat();
    let mut font = shorts(&[-12, 0, 0, 0, 400]);
    font.extend([0; 40]);
    let records = [
        meta(0x02FC, &words(&[2, 0, 0, 4])),
        meta(0x02FA, &words(&[1, 2, 0, 0, 0])),
        meta(0x02FB, &font),
        meta(0x012D, &words(&[0])),
        meta(0x012D, &words(&[1])),
        meta(0x012D, &words(&[2])),
        meta(0x0416, &shorts(&[90, 90, 0, 0])),
        meta(0x041B, &shorts(&[60, 60, 10, 10])),
        meta(0x0817, &shorts(&[0, 0, 10, 10, 50, 50, 0, 0])),
        meta(0x0538, &words(&[1, 3, 0, 0, 9, 0, 0, 9])),
        meta(0x0A32, &words(&[5, 5, 2, 4, 0, 0, 9, 9, 0x6261, 8, 8])),
        meta(0x0B41, &stretch),
    ];
    wmf(100, 100, 3, &records)
}

/// The same kinds of record as EMF, and EMF+ objects with their drawing.
fn emf_sample() -> Vec<u8> {
    let mut path = longs(&[0, 4, 0x0800]);
    path.extend([0, 40, 30, 0, 0, 30, 0xFF, 0xE2, 0, 1, 0, 2, 1, 1, 0x81]);
    let mut pen = longs(&[0, 0, 0x0120, 0, 0x4000_0000, 1, 2]);
    pen.extend(floats(&[2.0, 1.0]));
    pen.extend(longs(&[0, 0, -1]));
    let mut gradient = longs(&[0, 4, 2, 0]);
    gradient.extend(floats(&[0.0, 0.0, 9.0, 9.0]));
    gradient.extend(longs(&[-1, -256, 0, 0]));
    gradient.extend(floats(&[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
    let mut region = longs(&[0, 2, 4, 0x1000_0000]);
    region.extend(floats(&[0.0, 0.0, 9.0, 9.0]));
    region.extend(longs(&[0x1000_0002]));
    let image = longs(&[0, 1, 1, 1, 4, 0x0026_200A, 0, -1]);
    let mut font = longs(&[0]);
    font.extend(floats(&[12.0]));
    font.extend(longs(&[0, 0, 0, 1]));
    font.extend(words(&[65, 0]));
    let object = |kind: u16, id: u16, data: &[u8]| pr(0x4008, kind << 8 | id, data);
    let records = [
        pr(0x4001, 1, &longs(&[0, 0, 96, 96])),
        object(3, 0, &path),
        object(2, 1, &pen),
        object(1, 2, &gradient),
        object(4, 3, &region),
        object(5, 4, &image),
        object(6, 5, &font),
        pr(0x4034, 3, &[]),
        pr(0x4014, 0, &longs(&[2])),
        pr(0x4015, 0, &longs(&[1])),
        pr(0x4019, 1, &[longs(&[4]), floats(&[1.0; 8])].concat()),
        pr(
            0x401A,
            4,
            &[
                longs(&[0, 2]),
                floats(&[0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 9.0, 9.0]),
            ]
            .concat(),
        ),
        pr(
            0x401C,
            0x8005,
            &[
                longs(&[-1, 9, 1]),
                floats(&[0.0, 0.0, 9.0, 9.0]),
                words(&[65, 0]),
            ]
            .concat(),
        ),
        pr(0x4004, 0, &[]),
    ];
    let mut text = longs(&[0, 0, 0, 0, 1]);
    text.extend(floats(&[1.0, 1.0]));
    text.extend(longs(&[5, 5, 2, 76, 0, 0, 0, 0, 0, 80]));
    text.extend(words(&[65, 66]));
    text.extend(longs(&[7, 7]));
    let poly = [longs(&[0, 0, 9, 9, 1, 3, 3]), shorts(&[0, 0, 9, 0, 0, 9])].concat();
    emf(
        100,
        100,
        &[
            plus(&records),
            emr(39, &longs(&[1, 0, 255, 0])),
            emr(37, &longs(&[1])),
            emr(33, &[]),
            emr(17, &longs(&[8])),
            emr(91, &poly),
            emr(84, &text),
            emr(34, &longs(&[-1])),
        ],
    )
}

/// Reads, and paints small what is read.
fn survives(bytes: &[u8]) {
    let limits = Limits {
        bytes: 1 << 20,
        segments: 100_000,
        image_pixels: 1 << 20,
        svg_side: 64,
    };
    if let Ok(picture) = read(bytes, &fonts(), &limits, &NoProgress) {
        let scale = 64.0 / picture.width.max(picture.height);
        let layer = Layer::new(LayerId(1), picture.steps).unwrap();
        let mut pixels = Pixels {
            left: 0,
            top: 0,
            width: 0,
            height: 0,
            data: Vec::new(),
        };
        // Too many pixels is an answer too.
        let _ = cpu_painter().paint(
            &[layer],
            scale,
            None,
            &mut pixels,
            &kernkraft_fs::NoProgress,
        );
    }
}

fn samples() -> Vec<Vec<u8>> {
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\">\
                <rect width=\"5\" height=\"5\"/></svg>";
    vec![wmf_sample(), emf_sample(), svg.to_vec()]
}

#[test]
fn the_samples_are_read_whole() {
    for sample in samples() {
        let picture = draw(&sample).unwrap();
        assert!(!picture.steps.is_empty());
    }
}

#[test]
fn cut_files_never_panic() {
    for sample in samples() {
        for end in 0..sample.len() {
            survives(&sample[..end]);
        }
    }
}

#[test]
fn altered_bytes_never_panic() {
    for sample in samples() {
        for at in 0..sample.len() {
            for value in [0x00, 0x01, 0x7F, 0x80, 0xFF] {
                let mut altered = sample.clone();
                altered[at] = value;
                survives(&altered);
            }
        }
    }
}

#[test]
fn altered_words_never_panic() {
    for sample in samples() {
        for at in (0..sample.len().saturating_sub(4)).step_by(2) {
            for value in [u32::MAX, 0x7FFF_FFFF, 0x8000_0000, 0x7F7F_FFFF, 0x7FC0_0000] {
                let mut altered = sample.clone();
                altered[at..at + 4].copy_from_slice(&value.to_le_bytes());
                survives(&altered);
            }
        }
    }
}

#[test]
fn object_table_overflow_is_an_error() {
    let brush = meta(0x02FC, &words(&[0, 0, 0, 0]));
    assert!(matches!(
        draw(&wmf(9, 9, 1, &[brush.clone(), brush])),
        Err(MetafileError::ObjectTable)
    ));
    assert!(matches!(
        draw(&emf(9, 9, &[emr(39, &longs(&[9999, 0, 0, 0]))])),
        Err(MetafileError::ObjectTable)
    ));
}

#[test]
fn a_bitmap_past_the_limit_is_refused_before_it_is_made() {
    let mut huge = longs(&[40, 100_000, 100_000]);
    huge.extend(words(&[1, 32]));
    huge.extend(longs(&[0, 0, 0, 0, 0, 0]));
    let data = [
        &0x00CC_0020u32.to_le_bytes()[..],
        &shorts(&[2, 2, 0, 0, 9, 9, 0, 0]),
        &huge,
    ]
    .concat();
    assert!(matches!(
        draw(&wmf(9, 9, 0, &[meta(0x0B41, &data)])),
        Err(MetafileError::TooLarge("bitmap pixels"))
    ));
}

#[test]
fn a_coordinate_that_is_no_number_is_an_error() {
    let transform = emr(35, &floats(&[f32::NAN, 0.0, 0.0, 1.0, 0.0, 0.0]));
    assert!(matches!(
        draw(&emf(9, 9, &[transform])),
        Err(MetafileError::BadGeometry)
    ));
}

#[test]
fn endless_saves_and_clips_stop_at_their_limits() {
    let saves = vec![emr(33, &[]); 10_000];
    assert!(matches!(
        draw(&emf(9, 9, &saves)),
        Err(MetafileError::TooLarge("saved states"))
    ));
    // A turned box is no level one, so each clip lies inside the last.
    let mut clips = vec![emr(35, &floats(&[1.0, 0.1, -0.1, 1.0, 0.0, 0.0]))];
    clips.extend(vec![emr(30, &longs(&[0, 0, 9, 9])); 100]);
    assert!(matches!(
        draw(&emf(9, 9, &clips)),
        Err(MetafileError::TooLarge("clips inside one another"))
    ));
}

#[test]
fn far_points_and_fine_dashes_are_held_and_reported() {
    let pen = emr(38, &longs(&[1, 1, 0, 0, 0]));
    let records = [
        pen,
        emr(37, &longs(&[1])),
        emr(27, &longs(&[0, 0])),
        emr(54, &longs(&[i32::MAX, 5])),
    ];
    let picture = draw(&emf(1000, 1000, &records)).unwrap();
    assert_eq!(picture.skipped.len(), 1, "{:?}", picture.skipped);
    assert_eq!(
        picture.skipped[0].what,
        "points far outside the picture, drawn nearer"
    );
}

/// A polyline of `corners` points.
fn zigzag(corners: i16) -> Vec<i16> {
    (0..corners).flat_map(|i| [i % 90, (i * 7) % 90]).collect()
}

#[test]
fn a_large_clip_or_outline_copied_into_many_steps_counts_each_time() {
    let limits = Limits {
        segments: 2_000,
        ..Limits::default()
    };
    let too_much = |file: Vec<u8>| {
        assert!(matches!(
            read(&file, &fonts(), &limits, &NoProgress),
            Err(MetafileError::TooLarge("path segments"))
        ));
    };
    // A clip path of 200 lines, moved before each of 40 rectangles.
    let mut records = vec![emr(59, &[])];
    let poly = [longs(&[0, 0, 90, 90, 200]), shorts(&zigzag(200))].concat();
    records.push(emr(87, &poly));
    records.push(emr(60, &[]));
    records.push(emr(67, &longs(&[5])));
    for _ in 0..40 {
        records.push(emr(26, &longs(&[0, 0])));
        records.push(emr(43, &longs(&[0, 0, 9, 9])));
    }
    too_much(emf(99, 99, &records));
    // A gradient whose outline has 200 corners, filling 40 rectangles.
    let mut brush = longs(&[0, 3, 1, 0, -1]);
    brush.extend(floats(&[5.0, 5.0]));
    brush.extend(longs(&[1, -256]));
    let mut outline = longs(&[0, 200, 0x4000]);
    outline.extend(shorts(&zigzag(200)));
    outline.extend(vec![1u8; 200]);
    brush.extend(longs(&[outline.len() as i32]));
    brush.extend(outline);
    let mut plus_records = vec![
        pr(0x4001, 1, &longs(&[0, 0, 96, 96])),
        pr(0x4008, 1 << 8, &brush),
    ];
    for _ in 0..40 {
        let fill = [longs(&[0, 1]), shorts(&[0, 0, 9, 9])].concat();
        plus_records.push(pr(0x400A, 0x4000, &fill));
    }
    too_much(emf(99, 99, &[plus(&plus_records)]));
}

#[test]
fn a_dash_pattern_keeps_no_more_lengths_than_gdi_does() {
    let mut pen = longs(&[1, 0, 0, 0, 0, 0x0001_0007, 2, 0, 0, 0, 1000]);
    pen.extend(longs(&[4; 1000]));
    let records = [
        emr(95, &pen),
        emr(37, &longs(&[1])),
        emr(27, &longs(&[0, 0])),
        emr(54, &longs(&[50, 5])),
    ];
    let picture = draw(&emf(99, 99, &records)).unwrap();
    assert_eq!(
        picture.skipped[0].what,
        "a dash pattern of more than 16 lengths, cut short"
    );
}
