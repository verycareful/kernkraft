// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Damaged presentations are refused or read, never a panic.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kernkraft_pptx::SlideId;

/// A presentation that reaches most of the reader: two saves, numbered text,
/// an array property, a table and a macro project.
fn rich() -> Made {
    let numbered = shape(&ShapeSpec {
        kind: 202,
        id: 2049,
        flags: 0xA00,
        anchor: Some([576, 576, 4032, 1728]),
        textbox: vec![text_header(4), text_chars("One\rTwo")],
        client_data: vec![pp9(&[numbering(&[Some((3, 1))])])],
        ..ShapeSpec::default()
    });
    let outline: Vec<i16> = vec![0, 100, 50, 0, 100, 100];
    let freeform = shape(&ShapeSpec {
        kind: 0,
        id: 2050,
        flags: 0xA00,
        anchor: Some([2000, 576, 1728, 2600]),
        complex: vec![(0x0145, array(0xFFF0, 4, &shorts(&outline)))],
        headerless: vec![0x0145],
        ..ShapeSpec::default()
    });
    let cell = shape(&ShapeSpec {
        kind: 1,
        id: 2052,
        flags: 0xA02,
        child_anchor: Some([0, 0, 500, 500]),
        textbox: vec![text_header(4), text_chars("Cell")],
        ..ShapeSpec::default()
    });
    let line = shape(&ShapeSpec {
        kind: 20,
        id: 2053,
        flags: 0xA02,
        child_anchor: Some([0, 0, 500, 0]),
        ..ShapeSpec::default()
    });
    let table = shape(&ShapeSpec {
        id: 2051,
        flags: 0x201,
        group: Some([0, 0, 500, 500]),
        anchor: Some([576, 576, 1728, 1728]),
        tertiary: vec![(0x039F, 1)],
        ..ShapeSpec::default()
    });
    let table = container(0, 0xF003, &[table, cell, line]);
    let comment = container(
        0,
        0x2EE0,
        &[
            atom(0, 1, 0x0FBA, &utf16("A comment")),
            atom(
                0,
                0,
                0x2EE1,
                &words(&[1, 0x0003_07D4, 0x0005_0005, 0, 0, 100, 100]),
            ),
        ],
    );
    let mut made = presentation(vec![slide(
        &[numbered, freeform, table],
        &[pp10(&[comment])],
    )]);
    made.commit();
    made.add(
        3,
        slide(&[textbox(2049, [432, 576, 4032, 1008], "Again")], &[]),
    );
    made.commit();
    made
}

/// Reads and draws what is there; whether it succeeds does not matter.
fn open(bytes: &[u8]) {
    if let Ok((mut deck, _)) = read(bytes) {
        let _ = deck.layers(SlideId(256));
    }
}

#[test]
fn cut_and_altered_files_never_panic() {
    let whole = rich().bytes();
    for length in (0..whole.len()).step_by(61) {
        open(&whole[..length]);
    }
    let length = rich().length();
    for at in (0..length).step_by(3) {
        let mut made = rich();
        made.cut(at);
        open(&made.bytes());
    }
    // Each byte of the stream set to all ones, then to nothing: counts,
    // lengths, offsets and ids go far out of range.
    for at in 0..length {
        for value in [0xFF, 0x00] {
            let mut made = rich();
            made.alter(at, value);
            open(&made.bytes());
        }
    }
}
