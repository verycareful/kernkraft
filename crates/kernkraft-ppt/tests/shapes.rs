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

#[test]
fn a_group_keeps_its_own_coordinates() {
    // A group whose shapes are placed in its own 1000 by 500 space.
    let group = shape(&ShapeSpec {
        id: 2049,
        flags: 0x201,
        group: Some([0, 0, 1000, 500]),
        anchor: Some(PLACE),
        ..ShapeSpec::default()
    });
    let child = shape(&ShapeSpec {
        kind: 1,
        id: 2050,
        flags: 0xA02,
        child_anchor: Some([0, 0, 500, 500]),
        ..ShapeSpec::default()
    });
    let nested = container(0, 0xF003, &[group, child]);
    let mut made = presentation(vec![slide(&[nested], &[])]);
    let (deck, lost) = read(&made.bytes()).unwrap();
    assert_eq!(lost, []);
    let xml = saved(deck, SLIDE);
    // Master units are 1587.5 EMU each, a half rounding up.
    assert!(
        xml.contains(concat!(
            "<a:off x=\"914400\" y=\"914400\"/><a:ext cx=\"1828800\" cy=\"914400\"/>",
            "<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"1587500\" cy=\"793750\"/>"
        )),
        "{xml}"
    );
    assert!(
        xml.contains("<a:ext cx=\"793750\" cy=\"793750\"/>"),
        "{xml}"
    );
}

#[test]
fn a_quarter_turned_shape_takes_back_its_own_box() {
    // Turned a quarter turn, anchored by the box it fills when turned.
    let (xml, _) = one(&ShapeSpec {
        kind: 1,
        id: 2049,
        flags: 0xA00,
        anchor: Some([576, 1152, 1728, 2304]),
        properties: vec![(0x0004, 90 << 16)],
        ..ShapeSpec::default()
    });
    // The box is 576 by 1728 as it stands, so 1728 by 576 before the turn,
    // about the same middle.
    assert!(
        xml.contains(concat!(
            "<a:xfrm rot=\"5400000\"><a:off x=\"914400\" y=\"1828800\"/>",
            "<a:ext cx=\"2743200\" cy=\"914400\"/>"
        )),
        "{xml}"
    );
}

#[test]
fn a_picture_is_taken_from_the_pictures_stream() {
    // A PNG blip: its identifier, a tag byte, then the file.
    let file = b"\x89PNG\r\n\x1a\n-not-really-";
    let mut blip = vec![0; 16];
    blip.push(0xFF);
    blip.extend(file);
    let stream = atom(0, 0x6E0, 0xF01E, &blip);
    // Its blip store entry, which gives where it lies in the stream.
    let mut entry = vec![0; 36];
    entry[20..24].copy_from_slice(&u32::try_from(stream.len()).unwrap().to_le_bytes());
    let store = container(0, 0xF001, &[atom(2, 6, 0xF007, &entry)]);
    let mut parts = Parts {
        drawing_group: Some(container(0, 0x040B, &[container(0, 0xF000, &[store])])),
        ..Parts::default()
    };
    parts.slides.push((3, 256, Vec::new()));
    let frame = shape(&ShapeSpec {
        kind: 75,
        id: 2049,
        flags: 0xA00,
        anchor: Some(PLACE),
        properties: vec![(0x4104, 1)],
        ..ShapeSpec::default()
    });
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(3, slide(&[frame], &[]));
    made.pictures(stream);
    let (deck, lost) = read(&made.bytes()).unwrap();
    assert_eq!(lost, []);
    let xml = saved(deck, SLIDE);
    assert!(xml.contains("<a:blip r:embed=\"rId"), "{xml}");
}

#[test]
fn a_slide_shows_the_footer_its_master_has_a_place_for() {
    // The master's footer placeholder, then what the document says to show:
    // a slide number and a footer.
    let place = shape(&ShapeSpec {
        kind: 1,
        id: 2051,
        flags: 0xA00,
        anchor: Some([3900, 576, 2880, 4200]),
        placeholder: Some((2, 9, 0)),
        ..ShapeSpec::default()
    });
    let headers = container(
        3,
        0x0FD9,
        &[
            atom(0, 0, 0x0FDA, &shorts(&[0, 0x28])),
            atom(0, 2, 0x0FBA, &utf16("Across every slide")),
        ],
    );
    let mut parts = Parts {
        extra: vec![headers],
        ..Parts::default()
    };
    parts.slides.push((3, 256, Vec::new()));
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[place], &[]));
    made.add(3, slide(&[], &[]));
    let (deck, _) = read(&made.bytes()).unwrap();
    let xml = saved(deck, SLIDE);
    assert!(xml.contains("type=\"ftr\""), "{xml}");
    assert!(xml.contains("Across every slide"), "{xml}");
    // The master has no place for a number, so none is shown.
    assert!(!xml.contains("type=\"sldNum\""), "{xml}");
}

#[test]
fn a_mirrored_shape_turns_the_other_way() {
    // A line mirrored left to right and turned 30 degrees turns by 330 in
    // the deck; mirrored both ways it keeps its 30.
    for (flags, angle) in [(0xA40, "19800000"), (0xAC0, "1800000")] {
        let (xml, _) = one(&ShapeSpec {
            kind: 20,
            id: 2049,
            flags,
            anchor: Some(PLACE),
            properties: vec![(0x0004, 30 << 16)],
            ..ShapeSpec::default()
        });
        assert!(xml.contains(&format!("<a:xfrm rot=\"{angle}\"")), "{xml}");
    }
}
