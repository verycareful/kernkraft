// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading packages: parts, content types and relationships (ECMA-376
//! Part 2).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};

use common::{deflated, rels, stored, streamed_zip, types, zip};
use kernkraft_fs::{NoProgress, Progress};
use kernkraft_opc::{Limits, OpcError, Package, PartName, Target};

const MAIN: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";

fn name(n: &str) -> PartName {
    PartName::new(n).unwrap()
}

fn open(bytes: Vec<u8>) -> Package {
    Package::from_bytes(bytes, &Limits::default()).unwrap()
}

fn deck() -> Vec<u8> {
    let root = rels(
        r#"<Relationship Id="rId1" Type="http://example.org/office-document" Target="ppt/presentation.xml"/>"#,
    );
    let slide = rels(concat!(
        r#"<Relationship Id="rId1" Type="http://example.org/image" Target="../media/image1.png"/>"#,
        r#"<Relationship Id="rId2" Type="http://example.org/layout" Target="/ppt/slideLayouts/slideLayout1.xml"/>"#,
        r#"<Relationship Id="rId3" Type="http://example.org/hyperlink" Target="https://example.org/a%20b?q=1#f" TargetMode="External"/>"#,
        r#"<Relationship Id="rId4" Type="http://example.org/slide" Target="slide2.xml#top"/>"#,
        r#"<Relationship Id="rId5" Type="http://example.org/slide" Target="./../slides/./my%20slide.xml"/>"#,
    ));
    zip(&[
        types(),
        deflated("_rels/.rels", root.as_bytes()),
        deflated("ppt/presentation.xml", b"<p/>"),
        deflated("ppt/slides/slide1.xml", b"<s/>"),
        deflated("ppt/slides/_rels/slide1.xml.rels", slide.as_bytes()),
        stored("ppt/media/image1.png", b"not really a png"),
        stored("ppt/media/", b""),
        stored("[trash]/0000.dat", b"left behind"),
    ])
}

#[test]
fn reads_parts_types_and_relationships() {
    let package = open(deck());
    let parts: Vec<&str> = package.parts().map(PartName::as_str).collect();
    // In the order of the file; the type list, folders and names that are
    // not part names are not parts.
    assert_eq!(
        parts,
        [
            "/_rels/.rels",
            "/ppt/presentation.xml",
            "/ppt/slides/slide1.xml",
            "/ppt/slides/_rels/slide1.xml.rels",
            "/ppt/media/image1.png",
        ]
    );
    let presentation = name("/ppt/presentation.xml");
    assert_eq!(&*package.part(&presentation).unwrap(), b"<p/>");
    assert_eq!(package.content_type(&presentation), Some(MAIN));
    let image = name("/ppt/media/image1.png");
    assert!(matches!(package.part(&image).unwrap(), Cow::Borrowed(b) if b == b"not really a png"));
    assert_eq!(package.content_type(&image), Some("image/png"));
    let root = package.relationships(None).unwrap();
    assert_eq!(root.len(), 1);
    assert_eq!(root[0].id, "rId1");
    assert_eq!(root[0].kind, "http://example.org/office-document");
    assert_eq!(root[0].target, Target::Part(presentation.clone()));
    assert!(package
        .relationships(Some(&presentation))
        .unwrap()
        .is_empty());
    assert!(matches!(
        package.part(&name("/ppt/absent.xml")),
        Err(OpcError::Malformed { .. })
    ));
}

#[test]
fn relationship_targets_resolve_against_their_source() {
    let targets: Vec<Target> = open(deck())
        .relationships(Some(&name("/ppt/slides/slide1.xml")))
        .unwrap()
        .into_iter()
        .map(|r| r.target)
        .collect();
    let part = |n| Target::Part(name(n));
    assert_eq!(
        targets,
        [
            part("/ppt/media/image1.png"),
            part("/ppt/slideLayouts/slideLayout1.xml"),
            Target::External("https://example.org/a%20b?q=1#f".into()),
            part("/ppt/slides/slide2.xml"),
            part("/ppt/slides/my%20slide.xml"),
        ]
    );
}

/// One bad link leaves the others, and the part that holds them, readable.
#[test]
fn a_target_that_names_no_part_is_kept_as_broken() {
    let written = [
        // A web address without its external mark.
        "https://example.org/",
        "",
        "file:///C:/notes.txt",
        "a%2Fb",
        // Above the package's root.
        "../../..",
    ];
    let body: String = written
        .iter()
        .chain(&["slide2.xml"])
        .enumerate()
        .map(|(at, target)| format!(r#"<Relationship Id="rId{at}" Type="t" Target="{target}"/>"#))
        .collect();
    let package = open(zip(&[
        types(),
        deflated("ppt/slides/slide1.xml", b"<s/>"),
        deflated("ppt/slides/_rels/slide1.xml.rels", rels(&body).as_bytes()),
    ]));
    let targets: Vec<Target> = package
        .relationships(Some(&name("/ppt/slides/slide1.xml")))
        .unwrap()
        .into_iter()
        .map(|r| r.target)
        .collect();
    let mut expected: Vec<Target> = written
        .iter()
        .map(|t| Target::Broken((*t).to_owned()))
        .collect();
    expected.push(Target::Part(name("/ppt/slides/slide2.xml")));
    assert_eq!(targets, expected);
}

#[test]
fn part_names_match_without_case() {
    assert_eq!(
        name("/PPT/Slides/Slide1.XML"),
        name("/ppt/slides/slide1.xml")
    );
    assert_eq!(name("/a/my%20file.xml"), name("/a/my file.xml"));
    let package = open(deck());
    let shouted = name("/PPT/PRESENTATION.XML");
    assert_eq!(&*package.part(&shouted).unwrap(), b"<p/>");
    assert_eq!(package.content_type(&shouted), Some(MAIN));
    assert_eq!(
        package.content_type(&name("/ppt/media/IMAGE1.PNG")),
        Some("image/png")
    );
    let slide = name("/ppt/slides/SLIDE1.xml");
    assert_eq!(package.relationships(Some(&slide)).unwrap().len(), 5);
}

#[test]
fn part_names_that_are_not_names_are_refused() {
    for bad in [
        "", "/", "a.xml", "/a/", "/a//b", "/a/../b", "/a/./b", "/a%2Fb", "/a%5cb",
    ] {
        assert!(PartName::new(bad).is_err(), "{bad}");
    }
}

#[test]
fn xml_in_utf_16_is_read() {
    let utf16: Vec<u8> = std::iter::once(0xFEFF)
        .chain(common::TYPES.replace("UTF-8", "UTF-16").encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let package = open(zip(&[
        deflated("[Content_Types].xml", &utf16),
        deflated("ppt/presentation.xml", b"<p/>"),
    ]));
    assert_eq!(
        package.content_type(&name("/ppt/presentation.xml")),
        Some(MAIN)
    );
}

/// Other programs write packages this way, as a stream.
#[test]
fn entries_with_data_descriptors_are_read() {
    let bytes = streamed_zip(&[
        types(),
        deflated("ppt/presentation.xml", b"<p/>"),
        stored("ppt/media/image1.png", b"png"),
    ]);
    let package = open(bytes);
    let part = |n| package.part(&name(n)).unwrap().into_owned();
    assert_eq!(part("/ppt/presentation.xml"), b"<p/>");
    assert_eq!(part("/ppt/media/image1.png"), b"png");
}

#[derive(Default)]
struct Counting {
    last: AtomicU64,
    total: AtomicU64,
    cancel: bool,
}

impl Progress for Counting {
    fn report(&self, done: u64, total: u64, _stage: &str) {
        self.last.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }
    fn is_cancelled(&self) -> bool {
        self.cancel
    }
}

#[test]
fn opening_a_file_reports_progress_and_stops_when_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deck.pptx");
    let bytes = deck();
    std::fs::write(&path, &bytes).unwrap();
    let seen = Counting::default();
    let package = Package::open(&path, &Limits::default(), &seen).unwrap();
    assert_eq!(package.parts().count(), 5);
    assert_eq!(seen.last.load(Ordering::Relaxed), bytes.len() as u64);
    assert_eq!(seen.total.load(Ordering::Relaxed), bytes.len() as u64);
    let stop = Counting {
        cancel: true,
        ..Counting::default()
    };
    assert!(matches!(
        Package::open(&path, &Limits::default(), &stop),
        Err(OpcError::Cancelled)
    ));
    assert!(matches!(
        Package::open(&dir.path().join("absent"), &Limits::default(), &NoProgress),
        Err(OpcError::Io { .. })
    ));
    assert!(matches!(
        Package::open(dir.path(), &Limits::default(), &NoProgress),
        Err(OpcError::NotAPackage)
    ));
}
