// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a macro project out of a compound file.

#![allow(clippy::unwrap_used)]

mod support;

use kernkraft_opc::cfb::{self, Item};
use kernkraft_opc::Limits;
use kernkraft_vba::{run, Control, ModuleKind, Project, VbaError};
use support::Recorder;

/// A compressed container of literal bytes only ([MS-OVBA] section 2.4.1).
fn packed(bytes: &[u8]) -> Vec<u8> {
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

fn record(id: u16, data: &[u8]) -> Vec<u8> {
    let mut out = id.to_le_bytes().to_vec();
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// A `dir` stream (section 2.3.4.2) naming these modules; each source starts
/// after three bytes of its stream.
fn dir(modules: &[(&str, bool)]) -> Vec<u8> {
    let mut out = record(0x0001, &3u32.to_le_bytes());
    out.extend(record(0x0003, &1252u16.to_le_bytes()));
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

fn file(modules: &[(&str, bool, &str)]) -> Vec<u8> {
    let names: Vec<(&str, bool)> = modules.iter().map(|m| (m.0, m.1)).collect();
    let mut vba = vec![Item::Stream {
        name: "dir".to_owned(),
        data: packed(&dir(&names)),
    }];
    for (name, _, source) in modules {
        let mut data = vec![0xEE; 3];
        data.extend(packed(source.as_bytes()));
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
            name: "VBA".to_owned(),
            items: vba,
        },
    ])
    .unwrap()
}

#[test]
fn a_project_reads_and_runs() {
    let long = format!(
        "Attribute VB_Name = \"Module1\"\r\nSub Main()\r\n{}    Debug.Print n; \"\u{e9}\"\r\nEnd Sub\r\n",
        "    n = n + 1\r\n".repeat(400)
    );
    let mut modules = vec![
        ("Module1", true, ""),
        ("Score", false, "Attribute VB_Name = \"Score\"\r\n"),
        ("Slide1", false, ""),
    ];
    let mut data = file(&modules);
    let project = Project::read(data, &Limits::default()).unwrap();
    assert_eq!(project.name, "Quiz");
    assert_eq!(project.references, ["stdole"]);
    let kinds: Vec<(&str, ModuleKind)> = project
        .modules
        .iter()
        .map(|m| (m.name.as_str(), m.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("Module1", ModuleKind::Standard),
            ("Score", ModuleKind::Class),
            ("Slide1", ModuleKind::Document)
        ]
    );
    modules[0].2 = &long;
    data = file(&modules);
    let mut project = Project::read(data, &Limits::default()).unwrap();
    // The writer stored UTF-8 bytes, which read as Windows-1252.
    assert_eq!(
        project.modules[0].source,
        long.replace('\u{e9}', "\u{c3}\u{a9}")
    );
    project.modules[0].source = long;
    let mut host = Recorder::default();
    run(&project, "Main", &mut host, &Control::new()).unwrap();
    assert_eq!(host.printed, [" 400 \u{e9}"]);
}

#[test]
fn a_damaged_project_is_an_error() {
    let good = file(&[("Module1", true, "Sub Main()\r\nEnd Sub\r\n")]);
    assert!(Project::read(good.clone(), &Limits::default()).is_ok());
    for length in (0..good.len()).step_by(97) {
        let _ = Project::read(good[..length].to_vec(), &Limits::default());
    }
    let mut seed = 3u32;
    for _ in 0..3000 {
        let mut bad = good.clone();
        for _ in 0..4 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let at = (seed >> 8) as usize % bad.len();
            bad[at] = seed as u8;
        }
        let _ = Project::read(bad, &Limits::default());
    }
    assert!(matches!(
        Project::read(b"not a compound file".to_vec(), &Limits::default()),
        Err(VbaError::Project { .. })
    ));
}
