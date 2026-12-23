// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The values EMF+ records are made of ([MS-EMFPLUS] 2.2.2).

use kernkraft_scene::{Point, Rect, Rgba, Transform};

use crate::bytes::Bytes;
use crate::output::affine;
use crate::MetafileError;

/// How the points of a record are written.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Coding {
    Floats,
    Shorts,
    /// Each from the one before, in 7 or 15 bits (2.2.2.37).
    Relative,
}

impl Coding {
    pub fn of(compressed: bool, relative: bool) -> Coding {
        match (relative, compressed) {
            (true, _) => Coding::Relative,
            (false, true) => Coding::Shorts,
            (false, false) => Coding::Floats,
        }
    }
}

/// `count` points at `at`, and where they end.
pub(crate) fn points(
    data: Bytes<'_>,
    mut at: usize,
    count: usize,
    coding: Coding,
) -> Result<(Vec<Point>, usize), MetafileError> {
    let least = match coding {
        Coding::Floats => 8,
        Coding::Shorts => 4,
        Coding::Relative => 2,
    };
    let count = data.count(count, at, least)?;
    let mut all = Vec::with_capacity(count);
    let mut last = (0.0, 0.0);
    // One `EmfPlusInteger7` or `Integer15` (2.2.2.21, 2.2.2.22).
    let step = |at: &mut usize| -> Result<f64, MetafileError> {
        let first = data.u8(*at)?;
        if first & 0x80 == 0 {
            *at += 1;
            Ok(f64::from(((first << 1) as i8) >> 1))
        } else {
            let value = u16::from_be_bytes([first, data.u8(*at + 1)?]);
            *at += 2;
            Ok(f64::from(((value << 1) as i16) >> 1))
        }
    };
    for _ in 0..count {
        let point = match coding {
            Coding::Floats => {
                let p = (data.f32(at)?, data.f32(at + 4)?);
                at += 8;
                p
            }
            Coding::Shorts => {
                let p = (f64::from(data.i16(at)?), f64::from(data.i16(at + 2)?));
                at += 4;
                p
            }
            Coding::Relative => {
                last = (last.0 + step(&mut at)?, last.1 + step(&mut at)?);
                last
            }
        };
        all.push(point);
    }
    Ok((all, at))
}

/// A rectangle of floats, or of 16-bit integers when `short`.
pub(crate) fn rect(data: Bytes<'_>, at: usize, short: bool) -> Result<Rect, MetafileError> {
    let value = |i: usize| -> Result<f64, MetafileError> {
        if short {
            data.i16(at + 2 * i).map(f64::from)
        } else {
            data.f32(at + 4 * i)
        }
    };
    Ok(Rect {
        x: value(0)?,
        y: value(1)?,
        width: value(2)?,
        height: value(3)?,
    })
}

/// An `ARGB` value (2.2.2.1), stored blue first.
pub(crate) fn argb(data: Bytes<'_>, at: usize) -> Result<Rgba, MetafileError> {
    let [b, g, r, a] = data.u32(at)?.to_le_bytes();
    Ok(Rgba { r, g, b, a })
}

/// An `EmfPlusTransformMatrix` (2.2.2.47).
pub(crate) fn matrix(data: Bytes<'_>, at: usize) -> Result<Transform, MetafileError> {
    let mut m = [0.0; 6];
    for (i, v) in m.iter_mut().enumerate() {
        *v = data.f32(at + 4 * i)?;
    }
    Ok(affine(m[0], m[1], m[2], m[3], m[4], m[5]))
}
