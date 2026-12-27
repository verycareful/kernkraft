// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text formatting made record by record, as it comes out in the deck.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;

const PLACE: [i16; 4] = [576, 576, 4032, 1728];
const SLIDE: &str = "/ppt/slides/slide1.xml";

/// The formatting of two bulleted paragraphs of `length` characters each,
/// the closing break counted, whose characters are in groups 0 and 1.
fn two_bulleted(length: u32) -> Vec<u8> {
    let mut data = words(&[2 * length]);
    data.extend(0_u16.to_le_bytes());
    data.extend(words(&[1]));
    data.extend(1_u16.to_le_bytes());
    for group in 0_u16..2 {
        data.extend(words(&[length, 0x0400]));
        data.extend((group << 10).to_le_bytes());
    }
    atom(0, 0, 0x0FA1, &data)
}

#[test]
fn numbered_paragraphs_are_numbered() {
    let spec = ShapeSpec {
        kind: 202,
        id: 2049,
        flags: 0xA00,
        anchor: Some(PLACE),
        textbox: vec![text_header(4), text_chars("One\rTwo"), two_bulleted(4)],
        // A lower-case Roman numeral and a period from three, then a mark.
        client_data: vec![pp9(&[numbering(&[Some((6, 3)), None])])],
        ..ShapeSpec::default()
    };
    let mut made = presentation(vec![slide(&[shape(&spec)], &[])]);
    let (deck, lost) = read(&made.bytes()).unwrap();
    assert_eq!(lost, []);
    let xml = saved(deck, SLIDE);
    let paragraphs: Vec<&str> = xml.split("<a:p>").skip(1).collect();
    assert!(
        paragraphs[0].contains("<a:buAutoNum type=\"romanLcPeriod\" startAt=\"3\"/>"),
        "{xml}"
    );
    assert!(paragraphs[1].contains("<a:buChar "), "{xml}");
}

#[test]
fn text_kept_in_the_slide_list_is_numbered_from_the_document() {
    let frame = ShapeSpec {
        kind: 202,
        id: 2049,
        flags: 0xA00,
        anchor: Some(PLACE),
        // The first of the slide list's texts for this slide.
        textbox: vec![atom(0, 0, 0x0F9E, &words(&[0]))],
        ..ShapeSpec::default()
    };
    // A header for that text of slide 256, then an arabic numeral and a
    // parenthesis for its first group.
    let entry = [
        atom(0, 0, 0x0FAF, &words(&[256, 1])),
        numbering(&[Some((2, 1)), None]),
    ];
    let mut parts = Parts::default();
    parts.slides.push((
        3,
        256,
        vec![text_header(1), text_chars("One\rTwo"), two_bulleted(4)],
    ));
    parts.extra.push(pp9(&[container(0, 0x0FAE, &entry)]));
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(3, slide(&[shape(&frame)], &[]));
    let (deck, _) = read(&made.bytes()).unwrap();
    let xml = saved(deck, SLIDE);
    let paragraphs: Vec<&str> = xml.split("<a:p>").skip(1).collect();
    assert!(
        paragraphs[0].contains("<a:buAutoNum type=\"arabicParenR\"/>"),
        "{xml}"
    );
    assert!(paragraphs[1].contains("<a:buChar "), "{xml}");
}
