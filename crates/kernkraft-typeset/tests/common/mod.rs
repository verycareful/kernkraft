// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Builds Embedded OpenType files from a TrueType font, plain, compressed
//! with MicroType Express and XORed, from the W3C submissions of the two
//! formats, and reads glyphs back so that two fonts can be compared. The
//! compressor is a simple one: it is here to feed the reader, not to make
//! small files.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, HashMap};

// ---- sfnt reading

pub fn tables(font: &[u8]) -> BTreeMap<[u8; 4], Vec<u8>> {
    let count = be16(font, 4) as usize;
    (0..count)
        .map(|i| {
            let at = 12 + 16 * i;
            let tag: [u8; 4] = font[at..at + 4].try_into().unwrap();
            let offset = be32(font, at + 8) as usize;
            let length = be32(font, at + 12) as usize;
            (tag, font[offset..offset + length].to_vec())
        })
        .collect()
}

pub fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

pub fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn sfnt(version: u32, tables: &[([u8; 4], Vec<u8>, bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(version.to_be_bytes());
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0; 6]);
    let mut offset = 12 + 16 * tables.len();
    let mut body: Vec<u8> = Vec::new();
    for (tag, data, placed) in tables {
        out.extend(tag);
        out.extend([0; 4]);
        if *placed {
            out.extend((offset as u32).to_be_bytes());
            out.extend((data.len() as u32).to_be_bytes());
            body.extend_from_slice(data);
            offset += data.len();
        } else {
            out.extend([0; 8]);
        }
    }
    out.extend(body);
    out
}

/// The offsets of the glyphs in `glyf`, one more than there are glyphs.
fn loca(t: &BTreeMap<[u8; 4], Vec<u8>>) -> Vec<usize> {
    let long = be16(&t[b"head"], 50) == 1;
    let count = be16(&t[b"maxp"], 4) as usize + 1;
    let loca = &t[b"loca"];
    (0..count)
        .map(|i| {
            if long {
                be32(loca, 4 * i) as usize
            } else {
                2 * be16(loca, 2 * i) as usize
            }
        })
        .collect()
}

// ---- glyphs

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Glyph {
    pub contours: i16,
    pub bbox: [i16; 4],
    pub ends: Vec<u16>,
    pub points: Vec<Point>,
    pub components: Vec<u8>,
    /// The values the leading push instructions push.
    pub pushes: Vec<i16>,
    /// The instructions after the leading pushes.
    pub code: Vec<u8>,
    pub has_instructions: bool,
}

/// The leading push instructions of a glyph program, and where the rest
/// starts (TrueType instruction set: NPUSHB, NPUSHW, PUSHB, PUSHW).
pub fn split_pushes(program: &[u8]) -> (Vec<i16>, usize) {
    let mut values = Vec::new();
    let mut at = 0;
    while at < program.len() {
        let op = program[at];
        let (count, words, start) = match op {
            0x40 => (program[at + 1] as usize, false, at + 2),
            0x41 => (program[at + 1] as usize, true, at + 2),
            0xB0..=0xB7 => ((op - 0xB0) as usize + 1, false, at + 1),
            0xB8..=0xBF => ((op - 0xB8) as usize + 1, true, at + 1),
            _ => break,
        };
        let size = if words { 2 } else { 1 };
        if start + count * size > program.len() {
            break;
        }
        for i in 0..count {
            values.push(if words {
                be16(program, start + 2 * i) as i16
            } else {
                i16::from(program[start + i])
            });
        }
        at = start + count * size;
    }
    (values, at)
}

pub fn parse_glyph(data: &[u8]) -> Glyph {
    let mut g = Glyph::default();
    if data.is_empty() {
        return g;
    }
    g.contours = be16(data, 0) as i16;
    for (i, side) in g.bbox.iter_mut().enumerate() {
        *side = be16(data, 2 + 2 * i) as i16;
    }
    let mut at = 10;
    if g.contours < 0 {
        let mut instructions = false;
        loop {
            let flags = be16(data, at);
            let args = if flags & 0x1 != 0 { 4 } else { 2 };
            let scale = if flags & 0x8 != 0 {
                2
            } else if flags & 0x40 != 0 {
                4
            } else if flags & 0x80 != 0 {
                8
            } else {
                0
            };
            let size = 4 + args + scale;
            g.components.extend(&data[at..at + size]);
            at += size;
            instructions |= flags & 0x100 != 0;
            if flags & 0x20 == 0 {
                break;
            }
        }
        if instructions {
            let length = be16(data, at) as usize;
            let program = &data[at + 2..at + 2 + length];
            let (pushes, rest) = split_pushes(program);
            g.pushes = pushes;
            g.code = program[rest..].to_vec();
            g.has_instructions = true;
        }
        return g;
    }
    for i in 0..g.contours as usize {
        g.ends.push(be16(data, at + 2 * i));
    }
    at += 2 * g.contours as usize;
    let length = be16(data, at) as usize;
    let program = &data[at + 2..at + 2 + length];
    let (pushes, rest) = split_pushes(program);
    g.pushes = pushes;
    g.code = program[rest..].to_vec();
    g.has_instructions = true;
    at += 2 + length;
    let points = g.ends.last().map_or(0, |e| *e as usize + 1);
    let mut flags = Vec::with_capacity(points);
    while flags.len() < points {
        let f = data[at];
        at += 1;
        flags.push(f);
        if f & 0x8 != 0 {
            let repeat = data[at];
            at += 1;
            for _ in 0..repeat {
                flags.push(f);
            }
        }
    }
    let mut read = |short: u8, same: u8| {
        let mut value = 0i32;
        flags
            .iter()
            .map(|&f| {
                if f & short != 0 {
                    let d = i32::from(data[at]);
                    at += 1;
                    value += if f & same != 0 { d } else { -d };
                } else if f & same == 0 {
                    value += i32::from(be16(data, at) as i16);
                    at += 2;
                }
                value
            })
            .collect::<Vec<_>>()
    };
    let xs = read(0x2, 0x10);
    let ys = read(0x4, 0x20);
    g.points = flags
        .iter()
        .zip(xs.into_iter().zip(ys))
        .map(|(&f, (x, y))| Point {
            x,
            y,
            on: f & 1 != 0,
        })
        .collect();
    g
}

pub fn glyphs(font: &[u8]) -> Vec<Glyph> {
    let t = tables(font);
    let loca = loca(&t);
    let glyf = &t[b"glyf"];
    loca.windows(2)
        .map(|w| parse_glyph(&glyf[w[0]..w[1]]))
        .collect()
}

// ---- CTF writing

fn ushort255(out: &mut Vec<u8>, v: u16) {
    match v {
        0..=252 => out.push(v as u8),
        253..=505 => out.extend([255, (v - 253) as u8]),
        506..=761 => out.extend([254, (v - 506) as u8]),
        _ => {
            out.push(253);
            out.extend(v.to_be_bytes());
        }
    }
}

fn short255(out: &mut Vec<u8>, v: i16) {
    let magnitude = i32::from(v).unsigned_abs();
    if magnitude > 749 {
        out.push(253);
        out.extend(v.to_be_bytes());
        return;
    }
    if v < 0 {
        out.push(250);
    }
    match magnitude {
        0..=249 => out.push(magnitude as u8),
        250..=499 => out.extend([255, (magnitude - 250) as u8]),
        _ => out.extend([254, (magnitude - 500) as u8]),
    }
}

/// Push values with the Hop3 and Hop4 codes wherever the values repeat.
fn push_data(out: &mut Vec<u8>, v: &[i16]) {
    let mut i = 0;
    while i < v.len() {
        let a = if i >= 2 { Some(v[i - 2]) } else { None };
        if a.is_some()
            && i + 4 < v.len()
            && Some(v[i]) == a
            && Some(v[i + 2]) == a
            && Some(v[i + 4]) == a
        {
            out.push(252);
            short255(out, v[i + 1]);
            short255(out, v[i + 3]);
            i += 5;
        } else if a.is_some() && i + 2 < v.len() && Some(v[i]) == a && Some(v[i + 2]) == a {
            out.push(251);
            short255(out, v[i + 1]);
            i += 3;
        } else {
            short255(out, v[i]);
            i += 1;
        }
    }
}

/// One point's flag byte and coordinate bytes (the triplet encoding).
fn triplet(dx: i32, dy: i32) -> (u8, Vec<u8>) {
    let (ax, ay) = (dx.unsigned_abs(), dy.unsigned_abs());
    let sign = u8::from(dx > 0) | (u8::from(dy > 0) << 1);
    if dx == 0 && ay < 1280 {
        let index = 2 * (ay / 256) as u8 + u8::from(dy > 0);
        return (index, vec![(ay % 256) as u8]);
    }
    if dy == 0 && ax < 1280 {
        let index = 10 + 2 * (ax / 256) as u8 + u8::from(dx > 0);
        return (index, vec![(ax % 256) as u8]);
    }
    if (1..=64).contains(&ax) && (1..=64).contains(&ay) {
        let group = ((ax - 1) / 16) * 4 + (ay - 1) / 16;
        let data = ((((ax - 1) % 16) << 4) | ((ay - 1) % 16)) as u8;
        return (20 + 4 * group as u8 + sign, vec![data]);
    }
    if (1..=768).contains(&ax) && (1..=768).contains(&ay) {
        let group = ((ax - 1) / 256) * 3 + (ay - 1) / 256;
        let data = vec![((ax - 1) % 256) as u8, ((ay - 1) % 256) as u8];
        return (84 + 4 * group as u8 + sign, data);
    }
    if ax < 4096 && ay < 4096 {
        let bits = (ax << 12) | ay;
        return (120 + sign, bits.to_be_bytes()[1..].to_vec());
    }
    let mut data = (ax as u16).to_be_bytes().to_vec();
    data.extend((ay as u16).to_be_bytes());
    (124 + sign, data)
}

/// The three blocks of a CTF font made from `font`.
pub fn ctf(font: &[u8]) -> [Vec<u8>; 3] {
    let t = tables(font);
    let (mut glyf, mut pushes, mut code) = (Vec::new(), Vec::new(), Vec::new());
    for g in glyphs(font) {
        if g.contours == 0 {
            glyf.extend(0i16.to_be_bytes());
            continue;
        }
        let computed = [
            g.points.iter().map(|p| p.x).min(),
            g.points.iter().map(|p| p.y).min(),
            g.points.iter().map(|p| p.x).max(),
            g.points.iter().map(|p| p.y).max(),
        ];
        let explicit = g.contours > 0 && (0..4).any(|i| computed[i] != Some(i32::from(g.bbox[i])));
        if explicit {
            glyf.extend(0x7FFFi16.to_be_bytes());
        }
        glyf.extend(g.contours.to_be_bytes());
        if explicit || g.contours < 0 {
            for v in g.bbox {
                glyf.extend(v.to_be_bytes());
            }
        }
        if g.contours < 0 {
            glyf.extend(&g.components);
            if !g.has_instructions {
                continue;
            }
        } else {
            let mut previous = None;
            for &end in &g.ends {
                ushort255(&mut glyf, previous.map_or(end, |p| end - p));
                previous = Some(end);
            }
            let (mut flags, mut data) = (Vec::new(), Vec::new());
            let mut last = (0, 0);
            for p in &g.points {
                let (mut flag, bytes) = triplet(p.x - last.0, p.y - last.1);
                if !p.on {
                    flag |= 0x80;
                }
                flags.push(flag);
                data.extend(bytes);
                last = (p.x, p.y);
            }
            glyf.extend(flags);
            glyf.extend(data);
        }
        ushort255(&mut glyf, g.pushes.len() as u16);
        ushort255(&mut glyf, g.code.len() as u16);
        push_data(&mut pushes, &g.pushes);
        code.extend(&g.code);
    }
    let mut out: Vec<([u8; 4], Vec<u8>, bool)> = Vec::new();
    for (tag, data) in &t {
        match tag {
            b"glyf" => out.push((*tag, glyf.clone(), true)),
            b"loca" => out.push((*tag, Vec::new(), false)),
            b"cvt " => out.push((*tag, cvt(data), true)),
            _ => out.push((*tag, data.clone(), true)),
        }
    }
    [sfnt(be32(font, 0), &out), pushes, code]
}

fn cvt(table: &[u8]) -> Vec<u8> {
    let count = table.len() / 2;
    let mut out = (count as u16).to_be_bytes().to_vec();
    let mut previous = 0i16;
    for i in 0..count {
        let value = be16(table, 2 * i) as i16;
        let delta = value.wrapping_sub(previous);
        previous = value;
        let magnitude = i32::from(delta).unsigned_abs();
        let index = magnitude / 238;
        if index <= 8 && delta != i16::MIN {
            let rest = (magnitude % 238) as u8;
            if delta < 0 {
                out.extend([239 + index as u8, rest]);
            } else if index > 0 {
                out.extend([247 + index as u8, rest]);
            } else {
                out.push(rest);
            }
        } else {
            out.push(238);
            out.extend(delta.to_be_bytes());
        }
    }
    out
}

// ---- LZCOMP writing

struct Bits {
    out: Vec<u8>,
    used: u8,
}

impl Bits {
    fn put(&mut self, bit: bool) {
        if self.used == 0 {
            self.out.push(0);
            self.used = 8;
        }
        self.used -= 1;
        if bit {
            *self.out.last_mut().unwrap() |= 1 << self.used;
        }
    }

    fn value(&mut self, v: u32, bits: u32) {
        for i in (0..bits).rev() {
            self.put(v >> i & 1 != 0);
        }
    }
}

/// An adaptive Huffman tree, as the sample code keeps it.
struct Tree {
    up: Vec<usize>,
    child: Vec<[usize; 2]>,
    code: Vec<i32>,
    weight: Vec<u64>,
    index: Vec<usize>,
}

impl Tree {
    fn new(range: usize) -> Tree {
        let size = 2 * range;
        let mut t = Tree {
            up: (0..size).map(|i| i / 2).collect(),
            child: (0..size).map(|i| [2 * i, 2 * i + 1]).collect(),
            code: vec![-1; size],
            weight: vec![1; size],
            index: (0..range).map(|i| range + i).collect(),
        };
        for i in 0..range {
            t.code[range + i] = i as i32;
        }
        for i in (1..range).rev() {
            t.weight[i] = t.weight[2 * i] + t.weight[2 * i + 1];
        }
        if range > 256 && range < 512 {
            t.update(t.index[256]);
            t.update(t.index[257]);
            for _ in 0..12 {
                t.update(t.index[range - 3]);
            }
            for _ in 0..6 {
                t.update(t.index[range - 2]);
            }
        } else {
            for _ in 0..2 {
                for i in 0..range {
                    t.update(t.index[i]);
                }
            }
        }
        t
    }

    fn update(&mut self, mut a: usize) {
        while a != 1 {
            let w = self.weight[a];
            let mut b = a - 1;
            if self.weight[b] == w {
                while b > 0 && self.weight[b] == w {
                    b -= 1;
                }
                b += 1;
                if b > 1 {
                    self.swap(a, b);
                    a = b;
                }
            }
            self.weight[a] = w + 1;
            a = self.up[a];
        }
        self.weight[1] += 1;
    }

    fn swap(&mut self, a: usize, b: usize) {
        self.child.swap(a, b);
        self.code.swap(a, b);
        self.weight.swap(a, b);
        for n in [a, b] {
            if self.code[n] < 0 {
                let [l, r] = self.child[n];
                self.up[l] = n;
                self.up[r] = n;
            } else {
                self.index[self.code[n] as usize] = n;
            }
        }
    }

    fn write(&mut self, bits: &mut Bits, symbol: usize) {
        let leaf = self.index[symbol];
        let mut path = Vec::new();
        let mut a = leaf;
        while a != 1 {
            let up = self.up[a];
            path.push(self.child[up][1] == a);
            a = up;
        }
        for bit in path.into_iter().rev() {
            bits.put(bit);
        }
        self.update(leaf);
    }
}

/// The history the compressor and the reader start with.
fn preload() -> Vec<u8> {
    let mut p = Vec::new();
    for k in 0..32 {
        for j in 0..96 {
            p.push(k);
            p.push(j);
        }
    }
    for j in 0..=255u8 {
        p.extend([j; 4]);
    }
    p
}

fn run_length(data: &[u8]) -> Vec<u8> {
    let mut counts = [0u32; 256];
    for &b in data {
        counts[b as usize] += 1;
    }
    let escape = (0..256).min_by_key(|&i| counts[i]).unwrap() as u8;
    let mut out = vec![escape];
    let mut i = 0;
    while i < data.len() {
        let byte = data[i];
        let mut run = 1;
        while i + run < data.len() && data[i + run] == byte && run < 255 {
            run += 1;
        }
        if run > 3 {
            out.extend([escape, run as u8, byte]);
        } else {
            run = 1;
            if byte == escape {
                out.extend([escape, 0]);
            } else {
                out.push(byte);
            }
        }
        i += run;
    }
    out
}

/// One LZCOMP block holding `data`, run-length packed first when
/// `run_lengths`.
pub fn lzcomp(data: &[u8], run_lengths: bool) -> Vec<u8> {
    let packed = if run_lengths {
        run_length(data)
    } else {
        data.to_vec()
    };
    let mut bits = Bits {
        out: Vec::new(),
        used: 0,
    };
    bits.put(run_lengths);
    let mut distances = Tree::new(8);
    let mut lengths = Tree::new(8);
    bits.value(packed.len() as u32, 24);
    let mut ranges = 1;
    while (1usize << (3 * ranges)) < packed.len() {
        ranges += 1;
    }
    let dup2 = 256 + 8 * ranges;
    let mut symbols = Tree::new(dup2 + 3);
    let mut buffer = preload();
    let start = buffer.len();
    buffer.extend(&packed);
    let mut seen: HashMap<[u8; 3], usize> = HashMap::new();
    for i in 0..start.saturating_sub(2) {
        seen.insert(buffer[i..i + 3].try_into().unwrap(), i);
    }
    let mut at = start;
    while at < buffer.len() {
        let mut length = 0;
        let mut from = 0;
        if at + 3 <= buffer.len() {
            let key: [u8; 3] = buffer[at..at + 3].try_into().unwrap();
            if let Some(&p) = seen.get(&key) {
                while at + length < buffer.len()
                    && p + length < at
                    && buffer[p + length] == buffer[at + length]
                {
                    length += 1;
                }
                from = p;
            }
        }
        let distance = if length > 0 {
            at - from - length + 1
        } else {
            0
        };
        let longer = usize::from(distance >= 512);
        let step = if length >= 3 + longer && distance <= 1 << (3 * ranges) {
            let value = length - 2 - longer;
            let mut digits = Vec::new();
            let mut v = value;
            loop {
                digits.push(v % 4);
                v /= 4;
                if v == 0 {
                    break;
                }
            }
            digits.reverse();
            let code: Vec<usize> = digits
                .iter()
                .enumerate()
                .map(|(i, &d)| d | if i + 1 < digits.len() { 4 } else { 0 })
                .collect();
            let mut needed = 1;
            while (distance - 1) >> (3 * needed) != 0 {
                needed += 1;
            }
            symbols.write(&mut bits, 256 + 8 * (needed - 1) + code[0]);
            for &c in &code[1..] {
                lengths.write(&mut bits, c);
            }
            for i in (0..needed).rev() {
                distances.write(&mut bits, (distance - 1) >> (3 * i) & 7);
            }
            length
        } else {
            let byte = buffer[at];
            let dup = [2, 4, 6].iter().position(|&d| buffer[at - d] == byte);
            match dup {
                Some(i) => symbols.write(&mut bits, dup2 + i),
                None => symbols.write(&mut bits, byte as usize),
            }
            1
        };
        for i in at..at + step {
            if i + 3 <= buffer.len() {
                seen.insert(buffer[i..i + 3].try_into().unwrap(), i);
            }
        }
        at += step;
    }
    bits.out
}

/// The MicroType Express form of `font`.
pub fn mtx(font: &[u8], run_lengths: bool) -> Vec<u8> {
    let [a, b, c] = ctf(font).map(|block| lzcomp(&block, run_lengths));
    let mut out = vec![3];
    let u24 = |v: usize| (v as u32).to_be_bytes()[1..].to_vec();
    out.extend(u24(0x7F_FFFF));
    out.extend(u24(10 + a.len()));
    out.extend(u24(10 + a.len() + b.len()));
    out.extend(a);
    out.extend(b);
    out.extend(c);
    out
}

/// An EOT file of version 0x00020002 holding `font_data` with `flags`.
pub fn eot(font_data: &[u8], flags: u32) -> Vec<u8> {
    let data: Vec<u8> = if flags & 0x1000_0000 != 0 {
        font_data.iter().map(|b| b ^ 0x50).collect()
    } else {
        font_data.to_vec()
    };
    let mut out = Vec::new();
    for v in [0, data.len() as u32, 0x0002_0002, flags] {
        out.extend(v.to_le_bytes());
    }
    out.extend([0; 10]); // PANOSE
    out.extend([1, 0]); // Charset, Italic
    out.extend(400u32.to_le_bytes()); // Weight
    out.extend(0u16.to_le_bytes()); // fsType
    out.extend(0x504Cu16.to_le_bytes());
    out.extend([0; 16 + 8 + 4 + 16]); // Unicode ranges, code pages, checksum, reserved
    for name in ["Own", "Regular", "1", "Own Regular"] {
        let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        out.extend([0, 0]); // padding
        out.extend((utf16.len() as u16).to_le_bytes());
        out.extend(utf16);
    }
    out.extend([0, 0]); // Padding5
    out.extend(0u16.to_le_bytes()); // RootStringSize
    out.extend(0x5047_5342u32.to_le_bytes()); // RootStringCheckSum of nothing
    out.extend(0u32.to_le_bytes()); // EUDCCodePage
    out.extend([0, 0]); // Padding6
    out.extend(0u16.to_le_bytes()); // SignatureSize
    out.extend(0u32.to_le_bytes()); // EUDCFlags
    out.extend(0u32.to_le_bytes()); // EUDCFontSize
    out.extend(data);
    let size = out.len() as u32;
    out[..4].copy_from_slice(&size.to_le_bytes());
    out
}
