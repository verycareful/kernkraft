// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Whole presentations, made by hand, read into decks.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kernkraft_ppt::PptError;
use kernkraft_pptx::OpcError;
use kernkraft_pptx::SlideId;

#[test]
fn a_presentation_opens_with_its_slides_and_size() {
    let mut made = presentation(vec![
        slide(&[textbox(2049, [432, 576, 4032, 1008], "First")], &[]),
        slide(&[textbox(3073, [432, 576, 4032, 1008], "Second")], &[]),
    ]);
    let (mut deck, lost) = read(&made.bytes()).unwrap();
    assert_eq!(lost, []);
    // 5760 by 4320 master units, 576 to an inch.
    assert_eq!(deck.size(), (720.0, 540.0));
    assert_eq!(
        deck.slides().map(|s| s.id).collect::<Vec<_>>(),
        [SlideId(256), SlideId(257)]
    );
    assert_eq!(texts(&mut deck, 256), ["First"]);
    assert_eq!(texts(&mut deck, 257), ["Second"]);
}

#[test]
fn an_incrementally_saved_file_shows_its_last_state() {
    let mut made = presentation(vec![slide(
        &[textbox(2049, [432, 576, 4032, 1008], "Before")],
        &[],
    )]);
    made.commit();
    // A second save appends only the changed slide, under the same persist id.
    made.add(
        3,
        slide(&[textbox(2049, [432, 576, 4032, 1008], "After")], &[]),
    );
    made.commit();
    let (mut deck, _) = read(&made.bytes()).unwrap();
    assert_eq!(texts(&mut deck, 256), ["After"]);
}

#[test]
fn an_encrypted_file_that_names_no_session_cannot_be_opened() {
    let mut made = presentation(vec![slide(&[], &[])]);
    made.token = Some(0xF3D1_C4DF);
    assert!(matches!(
        read(&made.bytes()),
        Err(PptError::Container(OpcError::UnsupportedEncryption { .. }))
    ));
}

#[test]
fn another_compound_file_is_not_a_presentation() {
    let bytes = kernkraft_opc::cfb::write(&[kernkraft_opc::cfb::Item::Stream {
        name: "WordDocument".to_owned(),
        data: vec![0; 64],
    }])
    .unwrap();
    assert!(matches!(read(&bytes), Err(PptError::NotPowerPoint)));
}
