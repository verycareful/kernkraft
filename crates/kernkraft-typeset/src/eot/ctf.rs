// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A TrueType font from its Compact Table Format (MTX 4 to 7). `glyf` and
//! `cvt ` are translated back, `loca` is made again. `hdmx` and `VDMX`, the
//! device metrics of particular pixel sizes, are left out: text here is laid
//! out and drawn from the outlines at any size.

use std::collections::BTreeMap;

use crate::TypesetError;

/// Flags of a composite glyph's component (OpenType 1.9, `glyf`).
const ARGS_ARE_WORDS: u16 = 0x0001;
const HAS_SCALE: u16 = 0x0008;
const MORE_COMPONENTS: u16 = 0x0020;
const HAS_X_AND_Y_SCALE: u16 = 0x0040;
const HAS_TWO_BY_TWO: u16 = 0x0080;
const HAS_INSTRUCTIONS: u16 = 0x0100;
/// Flags of a simple glyph's point (OpenType 1.9, `glyf`).
const ON_CURVE: u8 = 0x01;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
const X_SAME_OR_POSITIVE: u8 = 0x10;
const Y_SAME_OR_POSITIVE: u8 = 0x20;
/// MTX 5.8: a contour count that says the count and bounding box follow.
const EXPLICIT_BOX: i16 = 0x7FFF;
/// MTX 5.9: the point flag bit of an off-curve point.
const OFF_CURVE: u8 = 0x80;
/// TrueType instructions that push: `NPUSHB`, `NPUSHW`, `PUSHB[0]` and
/// `PUSHW[0]`; `PUSHB` and `PUSHW` take one to eight values.
const NPUSHB: u8 = 0x40;
const NPUSHW: u8 = 0x41;
const PUSHB: u8 = 0xB0;
const PUSHW: u8 = 0xB8;
const SHORT_PUSH: usize = 8;
const LONG_PUSH: usize = 255;
/// `head`: where `checkSumAdjustment` and `indexToLocFormat` are, the sum the
/// adjustment completes and the long `loca` format (OpenType 1.9, `head`).
const HEAD_ADJUSTMENT: usize = 8;
const HEAD_LOCA_FORMAT: usize = 50;
const CHECKSUM_MAGIC: u32 = 0xB1B0_AFBA;
const LONG_LOCA: u16 = 1;
const MAXP_NUM_GLYPHS: usize = 4;
/// MTX 5.2: values below this are one byte.
const CVT_ONE_BYTE: u8 = 238;

fn broken(why: &'static str) -> TypesetError {
    TypesetError::EmbeddedFont(why)
}

/// Big-endian reads that fail at the end of a block.
struct Stream<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Stream<'a> {
    fn new(data: &'a [u8]) -> Self {
        Stream { data, at: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], TypesetError> {
        let end = self.at.checked_add(n).filter(|&end| end <= self.data.len());
        let end = end.ok_or(broken("a compressed table ends too soon"))?;
        let bytes = &self.data[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    fn u8(&mut self) -> Result<u8, TypesetError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, TypesetError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn i16(&mut self) -> Result<i16, TypesetError> {
        Ok(self.u16()? as i16)
    }

    fn u32(&mut self) -> Result<u32, TypesetError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// MTX 6.1.1: `255USHORT`.
    fn u255(&mut self) -> Result<u16, TypesetError> {
        Ok(match self.u8()? {
            253 => self.u16()?,
            255 => 253 + u16::from(self.u8()?),
            254 => 506 + u16::from(self.u8()?),
            code => u16::from(code),
        })
    }

    /// MTX 6.1.2: `255SHORT`.
    fn i255(&mut self) -> Result<i16, TypesetError> {
        let mut code = self.u8()?;
        if code == 253 {
            return self.i16();
        }
        let mut sign = 1;
        if code == 250 {
            sign = -1;
            code = self.u8()?;
        }
        let value = match code {
            255 => 250 + i16::from(self.u8()?),
            254 => 500 + i16::from(self.u8()?),
            code => i16::from(code),
        };
        Ok(sign * value)
    }
}

/// The sfnt of a CTF font's three blocks: the tables, the glyphs' pushed
/// values and their other instructions. No larger than `max`.
pub(super) fn rebuild(
    block: &[u8],
    pushes: &[u8],
    code: &[u8],
    max: usize,
) -> Result<Vec<u8>, TypesetError> {
    let mut directory = Stream::new(block);
    let version = directory.u32()?;
    let count = directory.u16()?;
    directory.take(6)?;
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    let mut total = 0usize;
    for _ in 0..count {
        let tag = directory.take(4)?;
        let tag = [tag[0], tag[1], tag[2], tag[3]];
        directory.take(4)?;
        let offset = directory.u32()? as usize;
        let length = directory.u32()? as usize;
        let data = offset
            .checked_add(length)
            .and_then(|end| block.get(offset..end))
            .ok_or(broken("a table runs past the end"))?;
        total += length;
        if total > max {
            return Err(broken("it is larger than any font this reads"));
        }
        tables.insert(tag, data.to_vec());
    }
    tables.remove(b"hdmx");
    tables.remove(b"VDMX");
    if let Some(cvt) = tables.get_mut(b"cvt ") {
        *cvt = control_values(cvt)?;
    }
    if let Some(glyf) = tables.get(b"glyf") {
        let count = tables
            .get(b"maxp")
            .and_then(|maxp| maxp.get(MAXP_NUM_GLYPHS..MAXP_NUM_GLYPHS + 2))
            .ok_or(broken("it has glyphs and no maxp table"))?;
        let count = u16::from_be_bytes([count[0], count[1]]);
        let mut sources = Sources {
            glyphs: Stream::new(glyf),
            pushes: Stream::new(pushes),
            code: Stream::new(code),
        };
        let mut glyf = Vec::new();
        let mut loca = Vec::with_capacity(4 * (usize::from(count) + 1));
        for _ in 0..count {
            loca.extend((glyf.len() as u32).to_be_bytes());
            sources.glyph(&mut glyf)?;
            glyf.resize(glyf.len().next_multiple_of(4), 0);
            if glyf.len() > max {
                return Err(broken("it is larger than any font this reads"));
            }
        }
        // Every byte of the three streams belongs to some glyph; any left
        // over means the data is not what it says.
        if [&sources.glyphs, &sources.pushes, &sources.code]
            .iter()
            .any(|stream| stream.at != stream.data.len())
        {
            return Err(broken("its glyph data does not add up"));
        }
        loca.extend((glyf.len() as u32).to_be_bytes());
        let head = tables
            .get_mut(b"head")
            .and_then(|head| head.get_mut(HEAD_LOCA_FORMAT..HEAD_LOCA_FORMAT + 2))
            .ok_or(broken("it has glyphs and no head table"))?;
        head.copy_from_slice(&LONG_LOCA.to_be_bytes());
        tables.insert(*b"glyf", glyf);
        tables.insert(*b"loca", loca);
    }
    Ok(assemble(version, tables))
}

/// MTX 5.2: `cvt ` values stored as differences from the one before.
fn control_values(table: &[u8]) -> Result<Vec<u8>, TypesetError> {
    let mut stream = Stream::new(table);
    let count = stream.u16()?;
    let mut out = Vec::with_capacity(2 * usize::from(count));
    let mut value = 0i16;
    for _ in 0..count {
        let code = stream.u8()?;
        let small = i16::from(CVT_ONE_BYTE);
        let delta = match code {
            248..=255 => i16::from(code - 247) * small + i16::from(stream.u8()?),
            239..=247 => -(i16::from(code - 239) * small + i16::from(stream.u8()?)),
            CVT_ONE_BYTE => stream.i16()?,
            _ => i16::from(code),
        };
        value = value.wrapping_add(delta);
        out.extend(value.to_be_bytes());
    }
    Ok(out)
}

struct Sources<'a> {
    glyphs: Stream<'a>,
    pushes: Stream<'a>,
    code: Stream<'a>,
}

impl Sources<'_> {
    /// Writes the next glyph as `glyf` holds it; nothing for an empty one.
    fn glyph(&mut self, out: &mut Vec<u8>) -> Result<(), TypesetError> {
        match self.glyphs.i16()? {
            0 => Ok(()),
            -1 => self.composite(out),
            EXPLICIT_BOX => {
                let contours = self.glyphs.i16()?;
                let bounds = [
                    self.glyphs.i16()?,
                    self.glyphs.i16()?,
                    self.glyphs.i16()?,
                    self.glyphs.i16()?,
                ];
                self.simple(out, contours, Some(bounds))
            }
            contours => self.simple(out, contours, None),
        }
    }

    fn composite(&mut self, out: &mut Vec<u8>) -> Result<(), TypesetError> {
        out.extend((-1i16).to_be_bytes());
        out.extend(self.glyphs.take(8)?);
        let mut instructed = false;
        loop {
            let flags = self.glyphs.u16()?;
            out.extend(flags.to_be_bytes());
            let args = if flags & ARGS_ARE_WORDS != 0 { 4 } else { 2 };
            let scale = if flags & HAS_SCALE != 0 {
                2
            } else if flags & HAS_X_AND_Y_SCALE != 0 {
                4
            } else if flags & HAS_TWO_BY_TWO != 0 {
                8
            } else {
                0
            };
            out.extend(self.glyphs.take(2 + args + scale)?);
            instructed |= flags & HAS_INSTRUCTIONS != 0;
            if flags & MORE_COMPONENTS == 0 {
                break;
            }
        }
        if instructed {
            self.instructions(out)?;
        }
        Ok(())
    }

    fn simple(
        &mut self,
        out: &mut Vec<u8>,
        contours: i16,
        bounds: Option<[i16; 4]>,
    ) -> Result<(), TypesetError> {
        let contours = u16::try_from(contours).map_err(|_| broken("a glyph has no contours"))?;
        let mut ends: Vec<u16> = Vec::with_capacity(usize::from(contours));
        for _ in 0..contours {
            let value = self.glyphs.u255()?;
            // The first is the first contour's last point, each after it the
            // number of points of its contour.
            let end = match ends.last() {
                None => Some(value),
                Some(&last) if value > 0 => last.checked_add(value),
                Some(_) => None,
            };
            ends.push(end.ok_or(broken("a glyph's contours do not follow each other"))?);
        }
        let count = ends.last().map_or(0, |&last| usize::from(last) + 1);
        let flags = self.glyphs.take(count)?;
        let mut points = Vec::with_capacity(count);
        let (mut x, mut y) = (0i16, 0i16);
        for &flag in flags {
            let (dx, dy) = self.point(flag & !OFF_CURVE)?;
            let beyond = broken("a glyph's points leave the coordinate range");
            x = x
                .checked_add(i16::try_from(dx).map_err(|_| beyond.clone())?)
                .ok_or(beyond.clone())?;
            y = y
                .checked_add(i16::try_from(dy).map_err(|_| beyond.clone())?)
                .ok_or(beyond)?;
            points.push((x, y, flag & OFF_CURVE == 0));
        }
        let bounds = bounds.unwrap_or_else(|| {
            let xs = points.iter().map(|p| p.0);
            let ys = points.iter().map(|p| p.1);
            [
                xs.clone().min().unwrap_or(0),
                ys.clone().min().unwrap_or(0),
                xs.max().unwrap_or(0),
                ys.max().unwrap_or(0),
            ]
        });
        out.extend(contours.to_be_bytes());
        bounds.iter().for_each(|v| out.extend(v.to_be_bytes()));
        ends.iter().for_each(|end| out.extend(end.to_be_bytes()));
        self.instructions(out)?;
        write_points(out, &points);
        Ok(())
    }

    /// MTX 5.11: the triplet encoding of a point's offset from the last.
    fn point(&mut self, index: u8) -> Result<(i32, i32), TypesetError> {
        // The sign of a value is its bit of `index`: set is positive.
        let signed = |value: i32, positive: u8| if positive != 0 { value } else { -value };
        let data = |stream: &mut Stream<'_>, n: usize| -> Result<u32, TypesetError> {
            Ok(stream
                .take(n)?
                .iter()
                .fold(0, |v, &b| v << 8 | u32::from(b)))
        };
        Ok(match index {
            0..=9 => {
                let dy = data(&mut self.glyphs, 1)? as i32 + i32::from(index / 2) * 256;
                (0, signed(dy, index & 1))
            }
            10..=19 => {
                let dx = data(&mut self.glyphs, 1)? as i32 + i32::from((index - 10) / 2) * 256;
                (signed(dx, index & 1), 0)
            }
            20..=83 => {
                let group = (index - 20) / 4;
                let byte = data(&mut self.glyphs, 1)? as i32;
                let dx = (byte >> 4) + 1 + i32::from(group / 4) * 16;
                let dy = (byte & 0xF) + 1 + i32::from(group % 4) * 16;
                (signed(dx, index & 1), signed(dy, index & 2))
            }
            84..=119 => {
                let group = (index - 84) / 4;
                let bytes = data(&mut self.glyphs, 2)? as i32;
                let dx = (bytes >> 8) + 1 + i32::from(group / 3) * 256;
                let dy = (bytes & 0xFF) + 1 + i32::from(group % 3) * 256;
                (signed(dx, index & 1), signed(dy, index & 2))
            }
            120..=123 => {
                let bits = data(&mut self.glyphs, 3)? as i32;
                (
                    signed(bits >> 12, index & 1),
                    signed(bits & 0xFFF, index & 2),
                )
            }
            _ => {
                let bits = data(&mut self.glyphs, 4)?;
                (
                    signed((bits >> 16) as i32, index & 1),
                    signed((bits & 0xFFFF) as i32, index & 2),
                )
            }
        })
    }

    /// The instruction length and instructions of a glyph: its pushed values
    /// (MTX 6) as push instructions, then the rest (MTX 7).
    fn instructions(&mut self, out: &mut Vec<u8>) -> Result<(), TypesetError> {
        let pushed = self.glyphs.u255()?;
        let length = self.glyphs.u255()?;
        let values = self.values(usize::from(pushed))?;
        let at = out.len();
        out.extend([0, 0]);
        write_pushes(out, &values);
        out.extend(self.code.take(usize::from(length))?);
        let total = u16::try_from(out.len() - at - 2)
            .map_err(|_| broken("a glyph's instructions are too long"))?;
        out[at..at + 2].copy_from_slice(&total.to_be_bytes());
        Ok(())
    }

    /// `count` pushed values, with the codes that repeat one between others
    /// (MTX 6.2.4).
    fn values(&mut self, count: usize) -> Result<Vec<i16>, TypesetError> {
        const HOP3: u8 = 251;
        const HOP4: u8 = 252;
        let mut values: Vec<i16> = Vec::with_capacity(count);
        while values.len() < count {
            let code = *self
                .pushes
                .data
                .get(self.pushes.at)
                .ok_or(broken("a compressed table ends too soon"))?;
            if code == HOP3 || code == HOP4 {
                self.pushes.at += 1;
                let repeated = values
                    .len()
                    .checked_sub(2)
                    .map(|i| values[i])
                    .ok_or(broken("a value repeats nothing"))?;
                let others = if code == HOP3 { 1 } else { 2 };
                values.push(repeated);
                for _ in 0..others {
                    values.push(self.pushes.i255()?);
                    values.push(repeated);
                }
            } else {
                values.push(self.pushes.i255()?);
            }
        }
        if values.len() != count {
            return Err(broken("the pushed values do not add up"));
        }
        Ok(values)
    }
}

fn write_pushes(out: &mut Vec<u8>, values: &[i16]) {
    let is_byte = |v: &i16| (0..=255).contains(v);
    for run in values.chunk_by(|a, b| is_byte(a) == is_byte(b)) {
        let bytes = is_byte(&run[0]);
        for group in run.chunks(LONG_PUSH) {
            if group.len() <= SHORT_PUSH {
                let base = if bytes { PUSHB } else { PUSHW };
                out.push(base + (group.len() - 1) as u8);
            } else {
                out.push(if bytes { NPUSHB } else { NPUSHW });
                out.push(group.len() as u8);
            }
            for &v in group {
                if bytes {
                    out.push(v as u8);
                } else {
                    out.extend(v.to_be_bytes());
                }
            }
        }
    }
}

/// The flags and coordinate differences of a simple glyph's points.
fn write_points(out: &mut Vec<u8>, points: &[(i16, i16, bool)]) {
    let mut flags = Vec::with_capacity(points.len());
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    let (mut last_x, mut last_y) = (0i16, 0i16);
    for &(x, y, on) in points {
        let mut flag = if on { ON_CURVE } else { 0 };
        let mut add = |delta: i32, short: u8, same: u8, out: &mut Vec<u8>| {
            if delta == 0 {
                flag |= same;
            } else if delta.unsigned_abs() <= u32::from(u8::MAX) {
                flag |= short | if delta > 0 { same } else { 0 };
                out.push(delta.unsigned_abs() as u8);
            } else {
                out.extend((delta as i16).to_be_bytes());
            }
        };
        add(
            i32::from(x) - i32::from(last_x),
            X_SHORT,
            X_SAME_OR_POSITIVE,
            &mut xs,
        );
        add(
            i32::from(y) - i32::from(last_y),
            Y_SHORT,
            Y_SAME_OR_POSITIVE,
            &mut ys,
        );
        flags.push(flag);
        (last_x, last_y) = (x, y);
    }
    out.extend(flags);
    out.extend(xs);
    out.extend(ys);
}

/// The sfnt of `tables` (OpenType 1.9, the table directory and checksums).
fn assemble(version: u32, mut tables: BTreeMap<[u8; 4], Vec<u8>>) -> Vec<u8> {
    if let Some(adjustment) = tables
        .get_mut(b"head")
        .and_then(|head| head.get_mut(HEAD_ADJUSTMENT..HEAD_ADJUSTMENT + 4))
    {
        adjustment.fill(0);
    }
    let count = tables.len() as u16;
    let selector = count.checked_ilog2().unwrap_or(0) as u16;
    let range = 16u16.wrapping_shl(u32::from(selector));
    let mut out = Vec::new();
    out.extend(version.to_be_bytes());
    out.extend(count.to_be_bytes());
    out.extend(range.to_be_bytes());
    out.extend(selector.to_be_bytes());
    out.extend(count.wrapping_mul(16).wrapping_sub(range).to_be_bytes());
    let mut offset = out.len() + 16 * tables.len();
    let mut head_at = None;
    for (tag, data) in &tables {
        out.extend(tag);
        out.extend(checksum(data).to_be_bytes());
        out.extend((offset as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        if tag == b"head" {
            head_at = Some(offset);
        }
        offset += data.len().next_multiple_of(4);
    }
    for data in tables.values() {
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let adjustment = CHECKSUM_MAGIC.wrapping_sub(checksum(&out));
    if let Some(field) =
        head_at.and_then(|at| out.get_mut(at + HEAD_ADJUSTMENT..at + HEAD_ADJUSTMENT + 4))
    {
        field.copy_from_slice(&adjustment.to_be_bytes());
    }
    out
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, word| {
        let mut bytes = [0; 4];
        bytes[..word.len()].copy_from_slice(word);
        sum.wrapping_add(u32::from_be_bytes(bytes))
    })
}
