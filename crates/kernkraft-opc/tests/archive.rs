// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A ZIP archive with no package rules, for containers such as EPUB's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{deflated, stored, zip};
use kernkraft_fs::{Expect, NoProgress};
use kernkraft_opc::{Archive, Limits};

fn names(archive: &Archive) -> Vec<String> {
    archive.names().map(str::to_owned).collect()
}

fn book() -> Vec<u8> {
    zip(&[
        stored("mimetype", b"application/epub+zip"),
        deflated("META-INF/container.xml", b"<container/>"),
        deflated(
            "OEBPS/a.xhtml",
            "<p>aaaaaaaaaaaaaaaaaaaa</p>".repeat(50).as_bytes(),
        ),
    ])
}

/// The bytes of an entry's local record: its header, name and packed data.
fn local_record<'a>(file: &'a [u8], name: &str) -> &'a [u8] {
    let at = file
        .windows(name.len())
        .position(|w| w == name.as_bytes())
        .unwrap()
        - 30;
    let packed = u32::from_le_bytes(file[at + 18..at + 22].try_into().unwrap()) as usize;
    &file[at..at + 30 + name.len() + packed]
}

#[test]
fn an_archive_reads_its_entries_and_goes_back_byte_for_byte() {
    let file = book();
    let archive = Archive::from_bytes(file.clone(), &Limits::default()).unwrap();
    assert_eq!(
        names(&archive),
        ["mimetype", "META-INF/container.xml", "OEBPS/a.xhtml"]
    );
    assert_eq!(
        &*archive.read("META-INF/container.xml").unwrap(),
        b"<container/>"
    );
    assert!(archive.read("no/such").is_err());
    assert_eq!(archive.to_bytes(Some("mimetype")).unwrap(), file);
}

#[test]
fn a_changed_entry_leaves_the_others_as_they_were() {
    let file = book();
    let mut archive = Archive::from_bytes(file.clone(), &Limits::default()).unwrap();
    archive.set("OEBPS/a.xhtml", b"<p>b</p>".to_vec());
    let written = archive.to_bytes(Some("mimetype")).unwrap();
    let read = Archive::from_bytes(written.clone(), &Limits::default()).unwrap();
    assert_eq!(&*read.read("OEBPS/a.xhtml").unwrap(), b"<p>b</p>");
    for name in ["mimetype", "META-INF/container.xml"] {
        assert_eq!(local_record(&written, name), local_record(&file, name));
    }
}

#[test]
fn entries_are_added_and_removed() {
    let mut archive = Archive::from_bytes(book(), &Limits::default()).unwrap();
    archive.set("OEBPS/new.xhtml", b"<p>new</p>".to_vec());
    archive.remove("META-INF/container.xml");
    assert_eq!(
        names(&archive),
        ["mimetype", "OEBPS/a.xhtml", "OEBPS/new.xhtml"]
    );
    let written = archive.to_bytes(None).unwrap();
    let read = Archive::from_bytes(written, &Limits::default()).unwrap();
    assert_eq!(names(&read), names(&archive));
    assert_eq!(
        &*read.read("OEBPS/a.xhtml").unwrap(),
        "<p>aaaaaaaaaaaaaaaaaaaa</p>".repeat(50).as_bytes()
    );
    assert!(!read.contains("META-INF/container.xml"));
}

/// The first entry is stored and leads, whatever the file had (EPUB 3.3 4.3.3).
#[test]
fn the_leading_entry_is_put_first_and_stored_with_no_extra_field() {
    let file = zip(&[
        deflated("a", "x".repeat(100).as_bytes()),
        deflated("mimetype", "m".repeat(100).as_bytes()),
    ]);
    let archive = Archive::from_bytes(file, &Limits::default()).unwrap();
    let written = archive.to_bytes(Some("mimetype")).unwrap();
    // Local header: signature, version, flags, method 0, ..., name length 8, extra 0.
    assert_eq!(&written[8..10], &[0, 0]);
    assert_eq!(&written[26..30], &[8, 0, 0, 0]);
    assert_eq!(&written[30..38], b"mimetype");
    assert_eq!(&written[38..138], "m".repeat(100).as_bytes());
    let read = Archive::from_bytes(written, &Limits::default()).unwrap();
    assert_eq!(names(&read), ["mimetype", "a"]);
}

#[test]
fn a_missing_leading_entry_is_no_error_and_nothing_moves() {
    let archive = Archive::from_bytes(book(), &Limits::default()).unwrap();
    assert_eq!(archive.to_bytes(Some("other")).unwrap(), book());
}

#[test]
fn a_save_writes_as_expected_and_keeps_a_file_that_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.zip");
    let mut archive = Archive::empty(&Limits::default());
    archive.set("mimetype", b"application/epub+zip".to_vec());
    archive
        .save(&path, Expect::Nothing, Some("mimetype"), &|_| Ok(()))
        .unwrap();
    let read = Archive::open(&path, &Limits::default(), &NoProgress).unwrap();
    assert_eq!(&*read.read("mimetype").unwrap(), b"application/epub+zip");
    assert!(archive
        .save(&path, Expect::Nothing, None, &|_| Ok(()))
        .is_err());
    // A refused check writes nothing.
    let before = std::fs::read(&path).unwrap();
    archive.set("b", b"b".to_vec());
    assert!(archive
        .save(&path, Expect::Anything, None, &|_| Err("no".to_owned()))
        .is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn an_archive_with_too_many_entries_is_refused() {
    let limits = Limits {
        max_entries: 2,
        ..Limits::default()
    };
    assert!(Archive::from_bytes(book(), &limits).is_err());
}
