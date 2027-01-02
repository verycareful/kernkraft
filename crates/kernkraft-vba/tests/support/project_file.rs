// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A `vbaProject.bin` written by hand ([MS-OVBA]).

#![allow(clippy::unwrap_used, dead_code)]

use kernkraft_opc::cfb::{self, Item};

/// A compressed container of literal bytes only ([MS-OVBA] section 2.4.1).
pub fn packed(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x01];
    // 3600 literals and their flag bytes stay under a chunk's 4096.
    for chunk in bytes.chunks(3600) {
        let mut body = Vec::new();
        for group in chunk.chunks(8) {
            body.push(0);
            body.extend_from_slice(group);
        }
        let header = 0xB000 | (body.len() + 2 - 3) as u16;
        out.extend_from_slice(&header.to_le_bytes());
        out.extend_from_slice(&body);
    }
    out
}

pub fn record(id: u16, data: &[u8]) -> Vec<u8> {
    let mut out = id.to_le_bytes().to_vec();
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// A `dir` stream (section 2.3.4.2) naming these modules; each source starts
/// after three bytes of its stream.
pub fn dir(code_page: u16, modules: &[(&str, bool)]) -> Vec<u8> {
    let mut out = record(0x0001, &3u32.to_le_bytes());
    out.extend(record(0x0003, &code_page.to_le_bytes()));
    out.extend(record(0x0004, b"Quiz"));
    // The version record's length field says 4 before its 6 bytes.
    out.extend([0x09, 0x00, 4, 0, 0, 0, 1, 0, 0, 0, 2, 0]);
    out.extend(record(0x0016, b"stdole"));
    out.extend(record(0x000F, &(modules.len() as u16).to_le_bytes()));
    for (name, procedural) in modules {
        out.extend(record(0x0019, name.as_bytes()));
        out.extend(record(0x001A, name.as_bytes()));
        out.extend(record(0x0031, &3u32.to_le_bytes()));
        out.extend(record(if *procedural { 0x0021 } else { 0x0022 }, &[]));
        out.extend(record(0x002B, &[]));
    }
    out.extend(record(0x0010, &[]));
    out
}

pub fn file(modules: &[(&str, bool, &str)]) -> Vec<u8> {
    let modules: Vec<(&str, bool, &[u8])> =
        modules.iter().map(|m| (m.0, m.1, m.2.as_bytes())).collect();
    file_in(1252, &modules)
}

/// A project that says its text is in `code_page`, with each module's source
/// as these bytes.
pub fn file_in(code_page: u16, modules: &[(&str, bool, &[u8])]) -> Vec<u8> {
    let names: Vec<(&str, bool)> = modules.iter().map(|m| (m.0, m.1)).collect();
    let mut vba = vec![Item::Stream {
        name: "dir".to_owned(),
        data: packed(&dir(code_page, &names)),
    }];
    for (name, _, source) in modules {
        let mut data = vec![0xEE; 3];
        data.extend(packed(source));
        vba.push(Item::Stream {
            name: (*name).to_owned(),
            data,
        });
    }
    let listing = "ID=\"{0}\"\r\nDocument=Slide1/&H00000000\r\nModule=Module1\r\nClass=Score\r\n\
                   Name=\"Quiz\"\r\n\r\n[Workspace]\r\nModule1=0, 0, 0, 0, C\r\n";
    cfb::write(&[
        Item::Stream {
            name: "PROJECT".to_owned(),
            data: listing.as_bytes().to_vec(),
        },
        Item::Storage {
            meta: [0; 36],
            name: "VBA".to_owned(),
            items: vba,
        },
    ])
    .unwrap()
}
