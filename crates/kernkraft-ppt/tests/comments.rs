// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The comments of a slide (MS-PPT sections 2.5.24 to 2.5.29) and what the
//! document keeps of their authors (section 2.4.19), as the older comments of
//! PresentationML (ECMA-376 Part 1, 19.4).

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kernkraft_pptx::SlideId;

/// A Comment10Container made on 5 March 2004 at 13:07:09.250.
fn comment(author: &str, initials: &str, text: &str, index: i32, month: u16) -> Vec<u8> {
    let mut settings = index.to_le_bytes().to_vec();
    for field in [2004, month, 5, 5, 13, 7, 9, 250_u16] {
        settings.extend(field.to_le_bytes());
    }
    settings.extend(words(&[1200, 640]));
    container(
        0,
        0x2EE0,
        &[
            atom(0, 0, 0x0FBA, &utf16(author)),
            atom(0, 1, 0x0FBA, &utf16(text)),
            atom(0, 2, 0x0FBA, &utf16(initials)),
            atom(0, 0, 0x2EE1, &settings),
        ],
    )
}

/// The document's CommentIndex10Container of an author.
fn author(name: &str, colour: u32, seed: u32) -> Vec<u8> {
    container(
        0,
        0x2EE4,
        &[
            atom(0, 0, 0x0FBA, &utf16(name)),
            atom(0, 0, 0x2EE5, &words(&[colour, seed])),
        ],
    )
}

fn made(comments: &[Vec<u8>]) -> Made {
    let index = pp10(&[author("Ada Byron", 5, 9)]);
    let parts = Parts {
        slides: vec![(3, 256, Vec::new())],
        extra: vec![container(0, 0x07D0, &[index])],
        ..Parts::default()
    };
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(3, slide(&[], &[pp10(comments)]));
    made
}

#[test]
fn each_comment_keeps_its_author_date_place_and_text() {
    let comments = [
        comment("Ada Byron", "AB", "First <line>\rSecond", 2, 3),
        comment("Grace", "G", "Another", 1, 13),
        // A number its author has already used.
        comment("Ada Byron", "AB", "Third", 2, 3),
    ];
    let (mut deck, lost) = read(&made(&comments).bytes()).unwrap();
    assert_eq!(lost, []);
    let found = deck.comments(SlideId(256)).unwrap();
    let seen: Vec<_> = found
        .iter()
        .map(|c| {
            (
                c.id.as_str(),
                c.author.as_str(),
                c.initials.as_str(),
                c.created.as_str(),
                c.text.as_str(),
                c.position,
            )
        })
        .collect();
    // Master units are eighths of a point; a thirteenth month is no date.
    let place = Some((150.0, 80.0));
    let date = "2004-03-05T13:07:09.250";
    assert_eq!(
        seen,
        [
            (
                "0:2",
                "Ada Byron",
                "AB",
                date,
                "First <line>\nSecond",
                place
            ),
            ("1:1", "Grace", "G", "", "Another", place),
            ("0:3", "Ada Byron", "AB", date, "Third", place),
        ]
    );
    deck.layers(SlideId(256)).unwrap();

    let (deck, _) = read(&made(&comments).bytes()).unwrap();
    let authors = saved(deck, "/ppt/commentAuthors.xml");
    // The first author takes the colour and the last number the document
    // keeps, the second the next colour.
    assert!(
        authors.contains("name=\"Ada Byron\" initials=\"AB\" lastIdx=\"9\" clrIdx=\"5\""),
        "{authors}"
    );
    assert!(
        authors.contains("name=\"Grace\" initials=\"G\" lastIdx=\"1\" clrIdx=\"1\""),
        "{authors}"
    );
}

#[test]
fn a_deck_with_no_comments_has_no_list_of_authors() {
    let (deck, lost) = read(&made(&[]).bytes()).unwrap();
    assert_eq!(lost, []);
    assert_eq!(deck.comments(SlideId(256)).unwrap(), []);
}
