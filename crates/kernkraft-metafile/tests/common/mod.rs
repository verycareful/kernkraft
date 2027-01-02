// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Pictures written by hand, record by record.

#![allow(clippy::unwrap_used, dead_code)]

use std::sync::Arc;

use kernkraft_font::FontList;
use kernkraft_fs::NoProgress;
use kernkraft_metafile::{read, Limits, MetafileError, Picture};
use kernkraft_scene::{Layer, LayerId, Painter, PainterOptions, Pixels, Step};
use kernkraft_typeset::fonts::FontSet;

/// A painter on the CPU, whatever this machine has: it takes a GPU only with
/// a state folder it can write to, and nothing can be made under a device
/// file.
pub fn cpu_painter() -> Painter {
    Painter::new(PainterOptions {
        state_dir: "/dev/null/painter".into(),
        cache_bytes: 0,
        allow_software_gpu: false,
    })
}

pub fn fonts() -> FontSet {
    FontSet::new(Vec::new(), Arc::new(FontList::default()))
}

pub fn draw(bytes: &[u8]) -> Result<Picture, MetafileError> {
    read(bytes, &fonts(), &Limits::default(), &NoProgress)
}

pub fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn shorts(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn longs(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A WMF record: its size in words, its function and its parameters.
pub fn meta(function: u16, parameters: &[u8]) -> Vec<u8> {
    let mut record = ((6 + parameters.len()) as u32 / 2).to_le_bytes().to_vec();
    record.extend(function.to_le_bytes());
    record.extend_from_slice(parameters);
    record
}

/// A placeable WMF of `width` by `height` logical units at 72 to the inch,
/// so a unit is a point, with room for `objects`.
pub fn wmf(width: i16, height: i16, objects: u16, records: &[Vec<u8>]) -> Vec<u8> {
    let mut file = 0x9AC6_CDD7u32.to_le_bytes().to_vec();
    file.extend(shorts(&[0, 0, 0, width, height]));
    file.extend(words(&[72, 0, 0, 0]));
    file.extend(plain_wmf(objects, records));
    file
}

pub fn plain_wmf(objects: u16, records: &[Vec<u8>]) -> Vec<u8> {
    let mut file = words(&[1, 9, 0x0300, 0, 0, objects, 0, 0, 0]);
    for record in records {
        file.extend_from_slice(record);
    }
    file.extend(meta(0, &[]));
    file
}

/// An EMF record: its type, its size in bytes and its fields.
pub fn emr(kind: u32, data: &[u8]) -> Vec<u8> {
    let mut record = kind.to_le_bytes().to_vec();
    let size = 8 + data.len().div_ceil(4) * 4;
    record.extend((size as u32).to_le_bytes());
    record.extend_from_slice(data);
    record.resize(size, 0);
    record
}

/// An EMF `width` by `height` pixels on a device of 96 pixels to the inch,
/// so a pixel is three quarters of a point.
pub fn emf(width: i32, height: i32, records: &[Vec<u8>]) -> Vec<u8> {
    // 2540 hundredths of a millimetre are an inch, 96 pixels.
    let hundredths = |pixels: i32| pixels * 2540 / 96;
    let mut header = longs(&[0, 0, width - 1, height - 1]);
    header.extend(longs(&[0, 0, hundredths(width), hundredths(height)]));
    header.extend(longs(&[0x464D_4520, 0x0001_0000, 0, 0]));
    header.extend(words(&[16, 0]));
    header.extend(longs(&[0, 0, 0]));
    // A device of 960 by 960 pixels and 254 by 254 millimetres.
    header.extend(longs(&[960, 960, 254, 254]));
    let mut file = emr(1, &header);
    for record in records {
        file.extend_from_slice(record);
    }
    file.extend(emr(14, &longs(&[0, 16, 20])));
    file
}

/// An EMF+ record inside its EMF comment.
pub fn plus(records: &[Vec<u8>]) -> Vec<u8> {
    let mut data = b"EMF+".to_vec();
    for record in records {
        data.extend_from_slice(record);
    }
    let mut comment = (data.len() as u32).to_le_bytes().to_vec();
    comment.extend(data);
    emr(70, &comment)
}

pub fn pr(kind: u16, flags: u16, data: &[u8]) -> Vec<u8> {
    let padded = data.len().div_ceil(4) * 4;
    let mut record = words(&[kind, flags]);
    record.extend((12 + padded as u32).to_le_bytes());
    record.extend((padded as u32).to_le_bytes());
    record.extend_from_slice(data);
    record.resize(12 + padded, 0);
    record
}

/// The picture painted at `scale` pixels to the point, over nothing, on a
/// canvas of the picture's size.
pub fn painted(picture: &Picture, scale: f64) -> Pixels {
    let layer = Layer::new(LayerId(1), picture.steps.clone()).unwrap();
    let empty = |width: u32, height: u32| Pixels {
        left: 0,
        top: 0,
        width,
        height,
        data: vec![0; width as usize * height as usize * 4],
    };
    let mut drawn = empty(0, 0);
    cpu_painter()
        .paint(&[layer], scale, None, &mut drawn, &kernkraft_fs::NoProgress)
        .unwrap();
    let mut canvas = empty(
        (picture.width * scale).round() as u32,
        (picture.height * scale).round() as u32,
    );
    for (row, line) in drawn
        .data
        .chunks_exact(drawn.width.max(1) as usize * 4)
        .enumerate()
    {
        for (column, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (drawn.left + column as i64, drawn.top + row as i64);
            if x >= 0 && y >= 0 && x < i64::from(canvas.width) && y < i64::from(canvas.height) {
                let at = (y as usize * canvas.width as usize + x as usize) * 4;
                canvas.data[at..at + 4].copy_from_slice(pixel);
            }
        }
    }
    canvas
}

/// The colour at `(x, y)` in points of a picture painted one to one.
pub fn at(pixels: &Pixels, x: u32, y: u32) -> [u8; 4] {
    let i = (y * pixels.width + x) as usize * 4;
    [0, 1, 2, 3].map(|c| pixels.data[i + c])
}

/// Every step, groups opened.
pub fn flat(steps: &[Step]) -> Vec<&Step> {
    let mut all = Vec::new();
    for step in steps {
        match step {
            Step::Group { steps, .. } => all.extend(flat(steps)),
            other => all.push(other),
        }
    }
    all
}

pub const RED: [u8; 4] = [255, 0, 0, 255];
pub const GREEN: [u8; 4] = [0, 255, 0, 255];
pub const BLUE: [u8; 4] = [0, 0, 255, 255];
pub const BLACK: [u8; 4] = [0, 0, 0, 255];
pub const WHITE: [u8; 4] = [255, 255, 255, 255];
pub const NOTHING: [u8; 4] = [0, 0, 0, 0];
