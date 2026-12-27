// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Shapes made record by record, as they come out in the deck.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;

const PLACE: [i16; 4] = [576, 576, 1728, 1152];
const SLIDE: &str = "/ppt/slides/slide1.xml";

/// The slide of one shape, as the deck saves it, with what was lost.
fn one(spec: &ShapeSpec) -> (String, Vec<String>) {
    let made = &mut presentation(vec![slide(&[shape(spec)], &[])]);
    let (deck, lost) = read(&made.bytes()).unwrap();
    (
        saved(deck, SLIDE),
        lost.into_iter().map(|l| l.what).collect(),
    )
}

#[test]
fn a_freeform_keeps_the_outline_an_editor_drew() {
    // A triangle whose arrays state their length without the header, as
    // PowerPoint writes them, with the editor's corner marks between lines.
    let points: Vec<i16> = vec![0, 100, 50, 0, 100, 100];
    let segments: Vec<i16> = [0x4000_u16, 0xAE00, 0x0001, 0xAF00, 0x0001, 0x6001, 0x8000]
        .iter()
        .map(|&v| i16::from_le_bytes(v.to_le_bytes()))
        .collect();
    let (xml, lost) = one(&ShapeSpec {
        kind: 0,
        id: 2049,
        flags: 0xA00,
        anchor: Some(PLACE),
        properties: vec![(0x0142, 100), (0x0143, 100)],
        complex: vec![
            (0x0145, array(0xFFF0, 4, &shorts(&points))),
            (0x0146, array(2, 2, &shorts(&segments))),
        ],
        headerless: vec![0x0145],
        ..ShapeSpec::default()
    });
    assert_eq!(lost, Vec::<String>::new());
    assert!(
        xml.contains(concat!(
            "<a:path w=\"100\" h=\"100\">",
            "<a:moveTo><a:pt x=\"0\" y=\"100\"/></a:moveTo>",
            "<a:lnTo><a:pt x=\"50\" y=\"0\"/></a:lnTo>",
            "<a:lnTo><a:pt x=\"100\" y=\"100\"/></a:lnTo>",
            "<a:close/></a:path>"
        )),
        "{xml}"
    );
}
