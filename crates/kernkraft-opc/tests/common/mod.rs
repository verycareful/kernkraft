// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! ZIP and compound files built byte by byte, from PKWARE's APPNOTE and
//! MS-CFB, so that a test can make files no well-behaved writer would.

#![allow(dead_code)]

use std::io::Write;

use flate2::{write::DeflateEncoder, Compression, Crc};

pub const STORED: u16 = 0;
pub const DEFLATE: u16 = 8;

pub struct Item {
    pub name: String,
    pub method: u16,
    pub data: Vec<u8>,
    pub crc: u32,
    /// The unpacked size the headers declare.
    pub size: u32,
}

fn crc(bytes: &[u8]) -> u32 {
    let mut c = Crc::new();
    c.update(bytes);
    c.sum()
}

pub fn stored(name: &str, bytes: &[u8]) -> Item {
    Item {
        name: name.into(),
        method: STORED,
        data: bytes.to_vec(),
        crc: crc(bytes),
        size: bytes.len() as u32,
    }
}

pub fn deflated(name: &str, bytes: &[u8]) -> Item {
    let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
    e.write_all(bytes).unwrap();
    Item {
        name: name.into(),
        method: DEFLATE,
        data: e.finish().unwrap(),
        crc: crc(bytes),
        size: bytes.len() as u32,
    }
}

pub fn zip(items: &[Item]) -> Vec<u8> {
    archive(items, false)
}

/// As a writer that cannot seek lays it out (APPNOTE, data descriptor): bit 3
/// is set, the local header holds no sizes, and they follow the data.
pub fn streamed_zip(items: &[Item]) -> Vec<u8> {
    archive(items, true)
}

/// Every size and offset held in ZIP64 records (APPNOTE, the ZIP64 extended
/// information field and end records), though none of them needs it.
pub fn zip64_zip(items: &[Item]) -> Vec<u8> {
    const VERSION: u16 = 45;
    const DATE: u16 = 0x21;
    const MARK16: [u8; 2] = [0xFF; 2];
    const MARK32: [u8; 4] = [0xFF; 4];
    let extra = |values: &[u64]| {
        let mut field = Vec::new();
        field.extend(1u16.to_le_bytes());
        field.extend((values.len() as u16 * 8).to_le_bytes());
        for v in values {
            field.extend(v.to_le_bytes());
        }
        field
    };
    let header = |item: &Item, extra_len: usize| {
        let mut fields = Vec::new();
        for v in [VERSION, 0, item.method, 0, DATE] {
            fields.extend(v.to_le_bytes());
        }
        fields.extend(item.crc.to_le_bytes());
        fields.extend(MARK32);
        fields.extend(MARK32);
        fields.extend((item.name.len() as u16).to_le_bytes());
        fields.extend((extra_len as u16).to_le_bytes());
        fields
    };
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for item in items {
        let offset = out.len() as u64;
        let (size, packed) = (u64::from(item.size), item.data.len() as u64);
        let local = extra(&[size, packed]);
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(header(item, local.len()));
        out.extend(item.name.as_bytes());
        out.extend(local);
        out.extend(&item.data);
        let held = extra(&[size, packed, offset]);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(VERSION.to_le_bytes());
        central.extend(header(item, held.len()));
        central.extend([0; 10]);
        central.extend(MARK32);
        central.extend(item.name.as_bytes());
        central.extend(held);
    }
    let start = out.len() as u64;
    let count = items.len() as u64;
    out.extend(&central);
    let end = out.len() as u64;
    out.extend(0x0606_4b50u32.to_le_bytes());
    out.extend(44u64.to_le_bytes());
    out.extend(VERSION.to_le_bytes());
    out.extend(VERSION.to_le_bytes());
    out.extend([0; 8]);
    for v in [count, count, central.len() as u64, start] {
        out.extend(v.to_le_bytes());
    }
    out.extend(0x0706_4b50u32.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(end.to_le_bytes());
    out.extend(1u32.to_le_bytes());
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend(MARK16);
    out.extend(MARK16);
    out.extend(MARK32);
    out.extend(MARK32);
    out.extend(0u16.to_le_bytes());
    out
}

fn archive(items: &[Item], streamed: bool) -> Vec<u8> {
    const VERSION: u16 = 20;
    // 1 January 1980, the earliest MS-DOS date.
    const DATE: u16 = 0x21;
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for item in items {
        let offset = out.len() as u32;
        let flags = if streamed { 1 << 3 } else { 0 };
        let sizes: Vec<u8> = [item.crc, item.data.len() as u32, item.size]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let header = |sizes: &[u8]| {
            let mut fields = Vec::new();
            for v in [VERSION, flags, item.method, 0, DATE] {
                fields.extend(v.to_le_bytes());
            }
            fields.extend(sizes);
            fields.extend((item.name.len() as u16).to_le_bytes());
            fields.extend(0u16.to_le_bytes());
            fields
        };
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(header(if streamed { &[0; 12] } else { &sizes }));
        out.extend(item.name.as_bytes());
        out.extend(&item.data);
        if streamed {
            out.extend(0x0807_4b50u32.to_le_bytes());
            out.extend(&sizes);
        }
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(VERSION.to_le_bytes());
        central.extend(header(&sizes));
        // Comment length, disk, internal and external attributes.
        central.extend([0; 10]);
        central.extend(offset.to_le_bytes());
        central.extend(item.name.as_bytes());
    }
    let start = out.len() as u32;
    let count = items.len() as u16;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    for v in [0, 0, count, count] {
        out.extend(v.to_le_bytes());
    }
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

pub const TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="PNG" ContentType="image/png"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>"#;

pub fn rels(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{body}</Relationships>"#
    )
}

pub fn types() -> Item {
    deflated("[Content_Types].xml", TYPES.as_bytes())
}

/// A version 3 compound file (MS-CFB) whose root holds one stream called
/// `stream`: a header, one FAT sector and one directory sector.
pub fn compound(stream: &str) -> Vec<u8> {
    const SECTOR: usize = 512;
    const MINI: usize = 64;
    const END: u32 = 0xFFFF_FFFE;
    const FAT: u32 = 0xFFFF_FFFD;
    const FREE: u32 = 0xFFFF_FFFF;
    const NONE: u32 = 0xFFFF_FFFF;
    const HELD: &[u8] = b"short";
    // The header, then the FAT, the directory, the mini FAT and the mini
    // stream, a sector each.
    let mut out = vec![0u8; SECTOR * 5];
    out[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
    // Minor and major version, byte order, sector and mini sector shifts.
    put(24, &[0x3E, 0, 3, 0, 0xFE, 0xFF, 9, 0, 6, 0]);
    put(44, &1u32.to_le_bytes()); // FAT sectors
    put(48, &1u32.to_le_bytes()); // first directory sector
    put(56, &4096u32.to_le_bytes()); // mini stream cutoff
    put(60, &2u32.to_le_bytes()); // first mini FAT sector
    put(64, &1u32.to_le_bytes()); // mini FAT sectors
    put(68, &END.to_le_bytes());
    for i in 0..109 {
        let v = if i == 0 { 0 } else { FREE };
        put(76 + i * 4, &v.to_le_bytes());
    }
    for i in 0..SECTOR / 4 {
        let v = match i {
            0 => FAT,
            1..=3 => END,
            _ => FREE,
        };
        put(SECTOR + i * 4, &v.to_le_bytes());
        put(
            SECTOR * 3 + i * 4,
            &if i == 0 { END } else { FREE }.to_le_bytes(),
        );
    }
    // Name, kind, left, right, child, first sector, size.
    let entries = [
        ("Root Entry", 5u8, NONE, NONE, 1, 3u32, MINI as u64),
        (stream, 2, NONE, NONE, NONE, 0, HELD.len() as u64),
    ];
    for (entry, (name, kind, left, right, child, start, size)) in entries.into_iter().enumerate() {
        let at = SECTOR * 2 + entry * 128;
        let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        put(at, &utf16);
        put(at + 64, &(utf16.len() as u16 + 2).to_le_bytes());
        put(at + 66, &[kind, 1]);
        put(at + 68, &left.to_le_bytes());
        put(at + 72, &right.to_le_bytes());
        put(at + 76, &child.to_le_bytes());
        put(at + 116, &start.to_le_bytes());
        put(at + 120, &size.to_le_bytes());
    }
    // The unused entries point nowhere (section 2.6.3).
    for entry in 2..SECTOR / 128 {
        for at in [68, 72, 76] {
            put(SECTOR * 2 + entry * 128 + at, &NONE.to_le_bytes());
        }
    }
    put(SECTOR * 4, HELD);
    out
}
