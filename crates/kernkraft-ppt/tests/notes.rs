// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Speaker notes and the notes master (MS-PPT sections 2.4.14.6 and 2.5.6).

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kernkraft_pptx::SlideId;

const BODY_PLACE: [i16; 4] = [2736, 432, 3888, 5040];
const IMAGE_PLACE: [i16; 4] = [432, 720, 3600, 2592];

/// The notes master: its header, slide image and body places.
fn notes_master() -> Vec<u8> {
    notes(
        0x8000_0000,
        &[
            placeholder(4098, (0, 10), [0, 0, 1872, 288], Some((4, "Head"))),
            placeholder(4099, (1, 5), IMAGE_PLACE, None),
            placeholder(4100, (2, 6), BODY_PLACE, Some((2, "Click to edit"))),
        ],
    )
}

/// Two slides, the second with a notes page saying `text`.
fn presentation_with_notes(text: &str, notes_styles: &[Vec<u8>]) -> Made {
    let parts = Parts {
        slides: vec![(3, 256, Vec::new()), (4, 257, Vec::new())],
        notes: vec![(6, 1)],
        notes_master: 5,
        ..Parts::default()
    };
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], notes_styles));
    made.add(3, slide(&[], &[]));
    let noted = container(
        0,
        0x03EE,
        &[
            slide_atom_with_notes(7, MASTER_ID, 1),
            drawing(&[], None),
            scheme_atom(SCHEME),
        ],
    );
    made.add(4, noted);
    made.add(5, notes_master());
    made.add(
        6,
        notes(
            257,
            &[
                placeholder(8194, (0, 11), IMAGE_PLACE, None),
                placeholder(8195, (1, 12), BODY_PLACE, Some((2, text))),
            ],
        ),
    );
    made
}

#[test]
fn speaker_notes_come_with_their_slide() {
    let mut made = presentation_with_notes("Say hello\rThen\u{b}wait", &[]);
    let (deck, lost) = read(&made.bytes()).unwrap();
    assert_eq!(lost, []);
    assert_eq!(deck.notes(SlideId(256)).unwrap(), "");
    assert_eq!(
        deck.notes(SlideId(257)).unwrap(),
        "Say hello\nThen\u{b}wait"
    );
    let xml = saved(deck, "/ppt/notesSlides/notesSlide1.xml");
    assert!(xml.contains("<p:ph type=\"sldImg\"/>"), "{xml}");
    assert!(xml.contains("<p:ph type=\"body\" idx=\"1\"/>"), "{xml}");
}

#[test]
fn the_notes_master_keeps_its_places_and_text_style() {
    // A notes style of one level that sets only the size, 14 points.
    let mut style = 1_u16.to_le_bytes().to_vec();
    style.extend(words(&[0, 0x0002_0000]));
    style.extend(14_u16.to_le_bytes());
    let mut made = presentation_with_notes("x", &[atom(0, 2, 0x0FA3, &style)]);
    let (deck, _) = read(&made.bytes()).unwrap();
    let xml = saved(deck, "/ppt/notesMasters/notesMaster1.xml");
    assert!(xml.contains("<p:ph type=\"hdr\""), "{xml}");
    assert!(xml.contains("<p:ph type=\"sldImg\" idx=\"2\"/>"), "{xml}");
    assert!(xml.contains("<p:ph type=\"body\" idx=\"3\"/>"), "{xml}");
    let styles = xml.split("<p:notesStyle>").nth(1).unwrap();
    assert!(styles.contains("sz=\"1400\""), "{styles}");
}
