// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The macro project of a presentation, and what the deck does not hold.

#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;

use common::*;
use kernkraft_fs::NoProgress;
use kernkraft_opc::{Limits, Package, PartName};
use kernkraft_ppt::NotCarried;
use kernkraft_pptx::{DeckKind, EditSession, Question, Saved, SlideId};

/// The persist id of the macro project.
const PROJECT: u32 = 9;

/// A compressed OLE storage record (MS-PPT section 2.10.36).
fn storage(bytes: &[u8]) -> Vec<u8> {
    let mut data = words(&[u32::try_from(bytes.len()).unwrap()]);
    let mut pack = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    pack.write_all(bytes).unwrap();
    data.extend(pack.finish().unwrap());
    atom(0, 1, 0x1011, &data)
}

#[test]
fn macros_and_what_is_lost_are_listed() {
    let project = b"a macro project, byte for byte".repeat(4);
    // A VBAInfoContainer in the document information list, naming the project.
    let info = container(0, 0x03FF, &[atom(2, 0, 0x0400, &words(&[PROJECT, 1, 2]))]);
    // A transition effect PresentationML has no name for, and a shape with
    // animation.
    let mut show = [0_u8; 16];
    show[9] = 12;
    let moving = shape(&ShapeSpec {
        kind: 1,
        id: 2049,
        flags: 0xA00,
        anchor: Some([576, 576, 1728, 1152]),
        client_data: vec![atom(0, 0, 0x1014, &[0; 28])],
        ..ShapeSpec::default()
    });
    let mut parts = Parts::default();
    parts.slides.push((3, 256, Vec::new()));
    parts.extra.push(container(0, 0x07D0, &[info]));
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(3, slide(&[moving], &[atom(0, 0, 0x03F9, &show)]));
    made.add(PROJECT, storage(&project));
    let (deck, lost) = read(&made.bytes()).unwrap();
    let on_slide = |what: &str| NotCarried {
        slide: Some(SlideId(256)),
        what: what.to_owned(),
    };
    assert!(lost.contains(&on_slide("animations")), "{lost:?}");
    assert!(lost.contains(&on_slide("a slide transition")), "{lost:?}");

    let folder = tempfile::tempdir().unwrap();
    let mut session = EditSession::new(deck);
    let plain = session.save_as(&folder.path().join("a.pptx"), DeckKind::Pptx, false, &[]);
    assert!(
        matches!(&plain, Ok(Saved::Asks(asks)) if asks == &[Question::DropsMacros]),
        "{plain:?}"
    );
    let kept = folder.path().join("a.pptm");
    session.save_as(&kept, DeckKind::Pptm, false, &[]).unwrap();
    let package = Package::open(&kept, &Limits::default(), &NoProgress).unwrap();
    let part = package
        .part(&PartName::new("/ppt/vbaProject.bin").unwrap())
        .unwrap();
    assert_eq!(part.as_ref(), project);
}
