// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Presentations protected with a password (MS-PPT section 2.3.7), encrypted
//! here as MS-OFFCRYPTO section 2.3.5 says.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use kernkraft_fs::NoProgress;
use kernkraft_opc::{Limits, Package, PartName};
use kernkraft_ppt::{NotCarried, PptError};
use kernkraft_pptx::{Deck, DeckKind, EditSession, OpcError, OpenOptions, Password, SlideId};
use rc4::cipher::{KeyInit, StreamCipher};
use rc4::Rc4;
use sha1::{Digest, Sha1};

const PASSWORD: &str = "Öffne dich";
const SALT: [u8; 16] = [3; 16];
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n-not-really-";

fn sha(parts: &[&[u8]]) -> Vec<u8> {
    let mut hash = Sha1::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().to_vec()
}

/// Encrypts `data` with the key of `block` (section 2.3.5.2).
fn apply(bits: u32, block: u32, data: &mut [u8]) {
    let password: Vec<u8> = utf16(PASSWORD);
    let base = sha(&[&SALT, &password]);
    let hash = sha(&[&base, &block.to_le_bytes()]);
    let mut key = hash[..bits as usize / 8].to_vec();
    if bits == 40 {
        key.resize(16, 0);
    }
    Rc4::new_from_slice(&key).unwrap().apply_keystream(data);
}

/// The encryption header and verifier (sections 2.3.5.1 and 2.3.5.5).
fn description(bits: u32) -> Vec<u8> {
    let mut header = words(&[0x04, 0, 0x6801, 0x8004, bits, 1, 0, 0]);
    header.extend(utf16("Microsoft Enhanced Cryptographic Provider v1.0\0"));
    // Version 3.2, the flags and the header's size.
    let mut out = shorts(&[3, 2]);
    out.extend(words(&[0x04, u32::try_from(header.len()).unwrap()]));
    out.extend(header);
    let verifier = [7_u8; 16];
    let mut check = verifier.to_vec();
    check.extend(sha(&[&verifier]));
    apply(bits, 0, &mut check);
    out.extend(words(&[16]));
    out.extend(SALT);
    out.extend(&check[..16]);
    out.extend(words(&[20]));
    out.extend(&check[16..]);
    out
}

/// A slide with text and a picture, protected with a key of `bits`.
fn protected(bits: u32) -> Made {
    // A PNG blip: its header, identifier, tag byte and file, each a field.
    let mut blip = vec![0; 16];
    blip.push(0xFF);
    blip.extend(PICTURE);
    let mut pictures = atom(0, 0x6E0, 0xF01E, &blip);
    let mut at = 0;
    for length in [8, 16, 1, PICTURE.len()] {
        apply(bits, 0, &mut pictures[at..at + length]);
        at += length;
    }
    let mut entry = vec![0; 36];
    entry[24] = 1;
    let store = container(0, 0xF001, &[atom(2, 6, 0xF007, &entry)]);
    let mut parts = Parts {
        drawing_group: Some(container(0, 0x040B, &[container(0, 0xF000, &[store])])),
        ..Parts::default()
    };
    parts.slides.push((3, 256, Vec::new()));
    let frame = shape(&ShapeSpec {
        kind: 75,
        id: 2050,
        flags: 0xA00,
        anchor: Some([576, 576, 1728, 1728]),
        properties: vec![(0x4104, 1)],
        ..ShapeSpec::default()
    });
    let words_on_it = textbox(2049, [2000, 576, 4032, 2600], "Kept secret");
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(3, slide(&[words_on_it, frame], &[]));
    made.pictures(pictures);
    made.encrypt(&description(bits), &|block, data| apply(bits, block, data));
    made
}

fn open(bytes: &[u8], password: Option<&str>) -> Result<(Deck, Vec<NotCarried>), PptError> {
    let (_folder, path) = write(bytes);
    let options = OpenOptions {
        password: password.map(Password::new),
        ..OpenOptions::default()
    };
    kernkraft_ppt::read(&path, &options, &NoProgress)
}

/// The picture part of the deck as it saves, which has to be protected with
/// the password.
fn saved_picture(deck: Deck) -> Vec<u8> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("saved.pptx");
    EditSession::new(deck)
        .save_as(&path, DeckKind::Pptx, false, &[])
        .unwrap();
    // A protected package is kept in a compound file.
    assert!(std::fs::read(&path)
        .unwrap()
        .starts_with(&[0xD0, 0xCF, 0x11, 0xE0]));
    let password = Password::new(PASSWORD);
    let package =
        Package::open_with(&path, Some(&password), &Limits::default(), &NoProgress).unwrap();
    let name = PartName::new("/ppt/media/image1.png").unwrap();
    package.part(&name).unwrap().into_owned()
}

#[test]
fn a_protected_presentation_opens_with_its_password_and_stays_protected() {
    for bits in [40, 128] {
        let (mut deck, lost) = open(&protected(bits).bytes(), Some(PASSWORD)).unwrap();
        assert_eq!(lost, []);
        assert!(deck.protected(), "{bits}");
        assert_eq!(texts(&mut deck, 256), ["Kept secret"], "{bits}");
        deck.layers(SlideId(256)).unwrap();
        assert_eq!(saved_picture(deck), PICTURE, "{bits}");
    }
}

#[test]
fn without_the_password_it_asks_and_a_wrong_one_is_said() {
    let bytes = protected(128).bytes();
    assert!(matches!(open(&bytes, None), Err(PptError::Encrypted)));
    assert!(matches!(
        open(&bytes, Some("guess")),
        Err(PptError::Container(OpcError::WrongPassword))
    ));
}

#[test]
fn a_plain_token_does_not_hide_that_it_is_encrypted() {
    // PowerPoint 2002 writes the plain token.
    let mut made = protected(128);
    made.token = Some(0xE391_C05F);
    assert!(matches!(
        open(&made.bytes(), None),
        Err(PptError::Encrypted)
    ));
}

#[test]
fn damaged_protected_files_never_panic() {
    let whole = protected(128).length();
    for at in (0..whole).step_by(5) {
        let mut made = protected(128);
        made.alter(at, 0xFF);
        let _ = open(&made.bytes(), Some(PASSWORD));
        let mut made = protected(128);
        made.cut(at);
        let _ = open(&made.bytes(), Some(PASSWORD));
    }
}
