// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Decks protected with a password: opened, saved, and the password set and
//! removed.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_fs::NoProgress;
use kernkraft_opc::cfb::{self, CompoundFile, Item};
use kernkraft_opc::{Limits, OpcError, Package};
use kernkraft_pptx::{
    Deck, EditSession, Op, OpenOptions, Password, PptxError, Saved, SlideId, SlideOp,
};

fn plain() -> PathBuf {
    let square = shape(2, "", &format!("{}{RED}", xfrm(10, 10, 20, 20)), "");
    Builder::new(vec![Slide::with(&square)]).file()
}

fn options(password: Option<&str>) -> OpenOptions {
    OpenOptions {
        password: password.map(Password::new),
        ..OpenOptions::default()
    }
}

fn open(path: &Path, password: Option<&str>) -> Result<EditSession, PptxError> {
    Deck::open(path, &options(password), &NoProgress).map(EditSession::new)
}

fn save_as(session: &mut EditSession, path: &Path) {
    let kind = kernkraft_pptx::DeckKind::Pptx;
    assert_eq!(
        session.save_as(path, kind, true, &[]).unwrap(),
        Saved::Written
    );
}

fn locked(dir: &Path) -> PathBuf {
    let path = dir.join("locked.pptx");
    let mut session = open(&plain(), None).unwrap();
    session.set_password(Some(Password::new("moss")));
    save_as(&mut session, &path);
    path
}

#[test]
fn a_protected_deck_opens_with_its_password_and_saves_protected() {
    let dir = tempfile::tempdir().unwrap();
    let path = locked(dir.path());
    assert!(matches!(
        open(&path, None),
        Err(PptxError::Package(OpcError::Encrypted))
    ));
    assert!(matches!(
        open(&path, Some("fern")),
        Err(PptxError::Package(OpcError::WrongPassword))
    ));
    let mut session = open(&path, Some("moss")).unwrap();
    assert!(session.deck().protected());
    assert!(!session.is_modified());
    assert!(session.deck().problems().is_empty());
    session
        .apply(Op::Slides(SlideOp::Hide {
            slides: vec![SlideId(256)],
            hidden: true,
        }))
        .unwrap();
    assert_eq!(session.save(&[]).unwrap(), Saved::Written);
    assert!(open(&path, None).is_err());
    let again = open(&path, Some("moss")).unwrap();
    assert!(again.deck().slides().next().unwrap().hidden);
}

#[test]
fn setting_and_removing_a_password_changes_the_deck_until_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = locked(dir.path());
    let mut session = open(&path, Some("moss")).unwrap();
    session.set_password(Some(Password::new("fern")));
    assert!(session.is_modified());
    session.set_password(Some(Password::new("moss")));
    assert!(!session.is_modified());
    session.set_password(None);
    assert!(session.is_modified());
    assert!(!session.deck().protected());
    assert_eq!(session.save(&[]).unwrap(), Saved::Written);
    assert!(!session.is_modified());
    let plain = open(&path, None).unwrap();
    assert!(!plain.deck().protected());
    assert_eq!(plain.deck().slides().len(), 1);
}

/// A copy of a protected deck is protected too.
#[test]
fn a_copy_keeps_the_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = locked(dir.path());
    let mut session = open(&path, Some("moss")).unwrap();
    let copy = dir.path().join("copy.pptx");
    assert_eq!(
        session.save_copy(&copy, false, &[]).unwrap(),
        Saved::Written
    );
    assert!(matches!(
        open(&copy, None),
        Err(PptxError::Package(OpcError::Encrypted))
    ));
    assert!(open(&copy, Some("moss")).is_ok());
}

/// An agile file whose description carries no integrity check opens, and says
/// that it could not be checked.
#[test]
fn a_deck_with_no_integrity_check_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = locked(dir.path());
    let file = CompoundFile::read(std::fs::read(&path).unwrap(), &Limits::default()).unwrap();
    let stream = |name: &str| file.stream(&[name]).unwrap().unwrap();
    let info = stream("EncryptionInfo");
    let xml = String::from_utf8(info[8..].to_vec()).unwrap();
    let from = xml.find("<dataIntegrity").unwrap();
    let to = from + xml[from..].find("/>").unwrap() + 2;
    let mut unchecked = info[..8].to_vec();
    unchecked.extend(format!("{}{}", &xml[..from], &xml[to..]).into_bytes());
    let held = cfb::write(&[
        Item::Stream {
            name: "EncryptionInfo".to_owned(),
            data: unchecked,
        },
        Item::Stream {
            name: "EncryptedPackage".to_owned(),
            data: stream("EncryptedPackage"),
        },
    ])
    .unwrap();
    std::fs::write(&path, &held).unwrap();
    assert!(Package::from_bytes_with(
        held,
        Some(&Password::new("moss")),
        &Limits::default(),
        &NoProgress
    )
    .unwrap()
    .integrity_unchecked());
    let session = open(&path, Some("moss")).unwrap();
    let problems = session.deck().problems();
    assert_eq!(problems.len(), 1);
    assert!(
        problems[0].what.contains("integrity"),
        "{}",
        problems[0].what
    );
}
