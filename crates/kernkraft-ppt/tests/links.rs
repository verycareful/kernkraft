// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Links and actions on shapes and text (MS-PPT sections 2.6.7 to 2.6.11,
//! 2.9.56 and 2.10.16), and the sounds they play (section 2.4.16).

#![allow(clippy::unwrap_used)]

mod common;

use common::*;

const PLACE: [i16; 4] = [576, 576, 1728, 2880];
const SLIDE: &str = "/ppt/slides/slide1.xml";

/// Two slides, the first holding `shapes`, with `extra` in the document.
fn two_slides(shapes: &[Vec<u8>], extra: Vec<Vec<u8>>) -> Vec<u8> {
    let parts = Parts {
        slides: vec![(3, 256, Vec::new()), (4, 257, Vec::new())],
        extra,
        ..Parts::default()
    };
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(3, slide(shapes, &[]));
    made.add(4, slide(&[], &[]));
    made.bytes()
}

fn box_with(id: u32, interactions: &[Interaction]) -> Vec<u8> {
    shape(&ShapeSpec {
        kind: 1,
        id,
        flags: 0xA00,
        anchor: Some(PLACE),
        client_data: interactions.iter().map(interaction).collect(),
        ..ShapeSpec::default()
    })
}

/// The id of the relationship to `target`.
fn id_of(links: &[(String, String)], target: &str) -> String {
    links
        .iter()
        .find(|(_, t)| t == target)
        .unwrap_or_else(|| panic!("{links:?} has no {target}"))
        .0
        .clone()
}

#[test]
fn shapes_keep_their_web_links_jumps_and_slide_links() {
    let shapes = [
        box_with(
            2049,
            &[
                Interaction {
                    link: 1,
                    action: 4,
                    link_to: 8,
                    ..Interaction::default()
                },
                Interaction {
                    instance: 1,
                    action: 3,
                    jump: 1,
                    ..Interaction::default()
                },
            ],
        ),
        box_with(
            2050,
            &[Interaction {
                link: 2,
                action: 4,
                link_to: 7,
                ..Interaction::default()
            }],
        ),
    ];
    let extra = vec![hyperlinks(&[
        (1, "https://example.org/a", ""),
        (2, "", "257,2,Two"),
    ])];
    let (deck, lost) = read(&two_slides(&shapes, extra)).unwrap();
    assert_eq!(lost, []);
    let (xml, links, _) = saved_with_links(deck, SLIDE);
    let web = id_of(&links, "https://example.org/a");
    assert!(
        xml.contains(&format!(
            "<a:hlinkClick r:id=\"{web}\"/><a:hlinkHover r:id=\"\" action=\"ppaction://hlinkshowjump?jump=nextslide\"/></p:cNvPr>"
        )),
        "{xml}"
    );
    let slide = id_of(&links, "/ppt/slides/slide2.xml");
    assert!(
        xml.contains(&format!(
            "<a:hlinkClick r:id=\"{slide}\" action=\"ppaction://hlinksldjump\"/>"
        )),
        "{xml}"
    );
}

#[test]
fn a_link_on_some_text_covers_those_letters_only() {
    let text = shape(&ShapeSpec {
        kind: 202,
        id: 2049,
        flags: 0xA00,
        anchor: Some(PLACE),
        textbox: vec![
            text_header(4),
            text_chars("see here now"),
            interaction(&Interaction {
                link: 1,
                action: 4,
                link_to: 8,
                ..Interaction::default()
            }),
            text_range(0, 4, 8),
        ],
        ..ShapeSpec::default()
    });
    let extra = vec![hyperlinks(&[(1, "https://example.org/b", "")])];
    let (deck, lost) = read(&two_slides(&[text], extra)).unwrap();
    assert_eq!(lost, []);
    let (xml, links, _) = saved_with_links(deck, SLIDE);
    let web = id_of(&links, "https://example.org/b");
    assert!(
        xml.contains(&format!(
            "<a:rPr><a:hlinkClick r:id=\"{web}\"/></a:rPr><a:t>here</a:t>"
        )),
        "{xml}"
    );
    assert!(xml.contains("<a:rPr/><a:t>see </a:t>"), "{xml}");
    assert!(xml.contains("<a:rPr/><a:t> now</a:t>"), "{xml}");
}

#[test]
fn a_click_sound_and_a_macro_come_across() {
    let shapes = [
        box_with(
            2049,
            &[Interaction {
                sound: 3,
                ..Interaction::default()
            }],
        ),
        box_with(
            2050,
            &[Interaction {
                action: 1,
                macro_name: "RunQuiz",
                ..Interaction::default()
            }],
        ),
    ];
    let extra = vec![sounds(&[(3, "chime", b"RIFF\x04\0\0\0WAVE")])];
    let (deck, lost) = read(&two_slides(&shapes, extra)).unwrap();
    assert_eq!(lost, []);
    let (xml, links, parts) = saved_with_links(deck, SLIDE);
    let sound = links
        .iter()
        .find(|(_, t)| t.starts_with("/ppt/media/") && t.ends_with(".wav"))
        .unwrap_or_else(|| panic!("{links:?}"));
    assert!(parts.contains(&sound.1), "{parts:?}");
    assert!(
        xml.contains(&format!(
            "<a:hlinkClick r:id=\"\" action=\"ppaction://noaction\"><a:snd r:embed=\"{}\" name=\"chime.wav\"/></a:hlinkClick>",
            sound.0
        )),
        "{xml}"
    );
    assert!(
        xml.contains("<a:hlinkClick r:id=\"\" action=\"ppaction://macro?name=RunQuiz\"/>"),
        "{xml}"
    );
}
