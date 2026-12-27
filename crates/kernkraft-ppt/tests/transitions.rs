// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The transition and advance of a slide (MS-PPT section 2.6.6) as
//! `p:transition` (ECMA-376 Part 1, 19.5).

#![allow(clippy::unwrap_used)]

mod common;

use common::*;

const SLIDE: &str = "/ppt/slides/slide1.xml";

const MANUAL: u16 = 1 << 0;
const SOUND: u16 = 1 << 4;
const LOOP: u16 = 1 << 6;
const STOP: u16 = 1 << 8;
const AUTO: u16 = 1 << 10;

fn show_info(time: u32, sound: u32, effect: u8, direction: u8, flags: u16, speed: u8) -> Vec<u8> {
    let mut data = words(&[time, sound]);
    data.extend([direction, effect]);
    data.extend(flags.to_le_bytes());
    data.extend([speed, 0, 0, 0]);
    atom(0, 0, 0x03F9, &data)
}

/// The slide with that show information, as the deck saves it.
fn one(info: Vec<u8>, extra: Vec<Vec<u8>>) -> (String, Vec<(String, String)>) {
    let parts = Parts {
        slides: vec![(3, 256, Vec::new())],
        extra,
        ..Parts::default()
    };
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(3, slide(&[], &[info]));
    let (deck, lost) = read(&made.bytes()).unwrap();
    assert_eq!(lost, []);
    let (xml, links, _) = saved_with_links(deck, SLIDE);
    (xml, links)
}

#[test]
fn each_effect_takes_its_own_element_and_direction() {
    // Effect, direction and the element, from the values of section 2.6.6.
    let cases: [(u8, u8, &str); 22] = [
        (0, 1, "<p:cut thruBlk=\"1\"/>"),
        (1, 0, "<p:random/>"),
        (2, 0, "<p:blinds dir=\"vert\"/>"),
        (3, 1, "<p:checker dir=\"vert\"/>"),
        (4, 4, "<p:cover dir=\"lu\"/>"),
        (5, 0, "<p:dissolve/>"),
        (6, 0, "<p:fade thruBlk=\"1\"/>"),
        (7, 3, "<p:pull dir=\"d\"/>"),
        (8, 1, "<p:randomBar dir=\"vert\"/>"),
        (9, 7, "<p:strips dir=\"rd\"/>"),
        (10, 1, "<p:wipe dir=\"u\"/>"),
        (11, 1, "<p:zoom dir=\"in\"/>"),
        (13, 3, "<p:split orient=\"vert\" dir=\"in\"/>"),
        (17, 0, "<p:diamond/>"),
        (18, 0, "<p:plus/>"),
        (19, 0, "<p:wedge/>"),
        (20, 2, "<p:push dir=\"r\"/>"),
        (21, 1, "<p:comb dir=\"vert\"/>"),
        (22, 0, "<p:newsflash/>"),
        (23, 0, "<p:fade/>"),
        (26, 8, "<p:wheel spokes=\"8\"/>"),
        (27, 0, "<p:circle/>"),
    ];
    for (effect, direction, element) in cases {
        let (xml, _) = one(show_info(0, 0, effect, direction, MANUAL, 2), Vec::new());
        let wanted = format!("</p:clrMapOvr><p:transition>{element}</p:transition>");
        assert!(xml.contains(&wanted), "effect {effect}: {xml}");
    }
}

#[test]
fn speed_and_advance_are_kept() {
    let (xml, _) = one(show_info(3000, 0, 10, 0, AUTO, 0), Vec::new());
    assert!(
        xml.contains(
            "<p:transition spd=\"slow\" advClick=\"0\" advTm=\"3000\"><p:wipe dir=\"l\"/></p:transition>"
        ),
        "{xml}"
    );
    let (xml, _) = one(show_info(0, 0, 0, 0, MANUAL, 1), Vec::new());
    assert!(!xml.contains("p:transition"), "{xml}");
}

#[test]
fn a_transition_plays_or_stops_a_sound() {
    let held = vec![sounds(&[(3, "whoosh", b"RIFF\x04\0\0\0WAVE")])];
    let (xml, links) = one(show_info(0, 3, 6, 0, MANUAL | SOUND | LOOP, 2), held);
    let sound = links.iter().find(|(_, t)| t.ends_with(".wav")).unwrap();
    assert!(
        xml.contains(&format!(
            "<p:sndAc><p:stSnd loop=\"1\"><p:snd r:embed=\"{}\" name=\"whoosh.wav\"/></p:stSnd></p:sndAc></p:transition>",
            sound.0
        )),
        "{xml}"
    );
    let (xml, _) = one(show_info(0, 0, 0, 0, MANUAL | STOP, 2), Vec::new());
    assert!(
        xml.contains("<p:transition><p:sndAc><p:endSnd/></p:sndAc></p:transition>"),
        "{xml}"
    );
}
