// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Saving packages: what was not edited goes back as it was (ECMA-376 Part 2),
//! and the file on disk is replaced only by a package that was checked.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod common;

use std::io::Cursor;
use std::path::PathBuf;

use common::{deflated, rels, stored, streamed_zip, types, zip, zip64_zip, Item, TYPES};
use kernkraft_fs::{Expect, FileStamp, FsError};
use kernkraft_opc::{Limits, OpcError, Package, PartName, Target};
use zip::ZipArchive;

const SLIDE: &str = "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const MAIN: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";

fn name(n: &str) -> PartName {
    PartName::new(n).unwrap()
}

fn open(bytes: &[u8]) -> Package {
    Package::from_bytes(bytes.to_vec(), &Limits::default()).unwrap()
}

/// One entry as it lies in an archive.
#[derive(Debug, PartialEq, Eq)]
struct Lying {
    name: String,
    /// The local header, the data and the data descriptor.
    local: Vec<u8>,
    packed: Vec<u8>,
}

/// The entries in the order of the central directory, each with the bytes up
/// to the next one.
fn lying(bytes: &[u8]) -> Vec<Lying> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut starts = Vec::new();
    let mut central = bytes.len();
    for at in 0..archive.len() {
        let file = archive.by_index_raw(at).unwrap();
        starts.push(file.header_start() as usize);
        central = central.min(file.central_header_start() as usize);
    }
    starts.push(central);
    starts.sort_unstable();
    (0..archive.len())
        .map(|at| {
            let file = archive.by_index_raw(at).unwrap();
            let start = file.header_start() as usize;
            let end = starts[starts.iter().position(|s| *s == start).unwrap() + 1];
            let data = file.data_start().unwrap() as usize;
            Lying {
                name: file.name().unwrap().into_owned(),
                local: bytes[start..end].to_vec(),
                packed: bytes[data..data + file.compressed_size() as usize].to_vec(),
            }
        })
        .collect()
}

fn names(bytes: &[u8]) -> Vec<String> {
    lying(bytes).into_iter().map(|e| e.name).collect()
}

/// A deck with parts Kern knows nothing of, among entries that are not parts.
fn items() -> Vec<Item> {
    let root = rels(
        r#"<Relationship Id="rId1" Type="http://example.org/office-document" Target="ppt/presentation.xml"/>"#,
    );
    let presentation = rels(
        r#"<Relationship Id="rId1" Type="http://example.org/slide" Target="slides/slide1.xml"/>"#,
    );
    let slide = rels(concat!(
        r#"<Relationship Id="rId1" Type="http://example.org/image" Target="../media/image1.png"/>"#,
        r#"<Relationship Id="rId3" Type="http://example.org/unknown" Target="../unknown/data.bin"/>"#,
        r#"<Relationship Id="rId10" Type="http://example.org/link" Target="https://example.org/" TargetMode="External"/>"#,
    ));
    let types = TYPES.replace(
        "</Types>",
        &format!(r#"<Override PartName="/ppt/slides/slide1.xml" ContentType="{SLIDE}"/></Types>"#),
    );
    vec![
        deflated("[Content_Types].xml", types.as_bytes()),
        deflated("_rels/.rels", root.as_bytes()),
        deflated("ppt/presentation.xml", b"<p/>"),
        deflated("ppt/_rels/presentation.xml.rels", presentation.as_bytes()),
        stored("ppt/slides/", b""),
        deflated("ppt/slides/slide1.xml", b"<s>one</s>"),
        deflated("ppt/slides/_rels/slide1.xml.rels", slide.as_bytes()),
        deflated("ppt/media/image1.png", &[7; 4000]),
        stored("ppt/unknown/data.bin", b"\0\x01\x02 from another program"),
        stored("[trash]/0000.dat", b"left behind"),
    ]
}

fn deck() -> Vec<u8> {
    zip(&items())
}

fn unpacked(bytes: &[u8], part: &str) -> Vec<u8> {
    open(bytes).part(&name(part)).unwrap().into_owned()
}

fn text(bytes: &[u8], part: &str) -> String {
    String::from_utf8(unpacked(bytes, part)).unwrap()
}

/// The type list, which is no part.
fn type_list(bytes: &[u8]) -> String {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name("[Content_Types].xml").unwrap();
    let mut out = String::new();
    std::io::Read::read_to_string(&mut file, &mut out).unwrap();
    out
}

#[test]
fn an_unchanged_package_is_written_as_it_was() {
    let items = items();
    for bytes in [zip(&items), streamed_zip(&items)] {
        assert_eq!(open(&bytes).to_bytes().unwrap(), bytes);
    }
}

#[test]
fn untouched_entries_keep_their_compressed_bytes() {
    for source in [deck(), streamed_zip(&items())] {
        let mut package = open(&source);
        package
            .set_part(
                name("/ppt/slides/slide1.xml"),
                SLIDE,
                b"<s>two</s>".to_vec(),
            )
            .unwrap();
        let out = package.to_bytes().unwrap();
        for (before, after) in lying(&source).iter().zip(lying(&out)) {
            if before.name == "ppt/slides/slide1.xml" {
                assert_ne!(before.packed, after.packed);
            } else {
                assert_eq!(*before, after);
            }
        }
        assert_eq!(text(&out, "/ppt/slides/slide1.xml"), "<s>two</s>");
    }
}

#[test]
fn unknown_parts_survive_an_edit() {
    let source = deck();
    let mut package = open(&source);
    package
        .set_part(
            name("/ppt/presentation.xml"),
            MAIN,
            b"<p>edited</p>".to_vec(),
        )
        .unwrap();
    let out = package.to_bytes().unwrap();
    let before = lying(&source);
    let after = lying(&out);
    assert_eq!(before.len(), after.len());
    for (before, after) in before.iter().zip(&after) {
        if before.name != "ppt/presentation.xml" {
            assert_eq!(before, after);
        }
    }
    assert_eq!(
        unpacked(&out, "/ppt/unknown/data.bin"),
        b"\0\x01\x02 from another program"
    );
    assert_eq!(text(&out, "/ppt/presentation.xml"), "<p>edited</p>");
}

#[test]
fn entry_order_and_content_types_first_are_kept() {
    let source = deck();
    let mut package = open(&source);
    package.remove_part(&name("/ppt/media/image1.png"));
    package
        .set_part(name("/ppt/slides/slide2.xml"), SLIDE, b"<s/>".to_vec())
        .unwrap();
    package
        .set_part(name("/ppt/slides/slide1.xml"), SLIDE, b"<s/>".to_vec())
        .unwrap();
    let mut expected = names(&source);
    expected.retain(|n| n != "ppt/media/image1.png");
    expected.push("ppt/slides/slide2.xml".to_owned());
    let out = package.to_bytes().unwrap();
    assert_eq!(names(&out), expected);
    assert_eq!(expected[0], "[Content_Types].xml");
    // The same order as the parts are listed in.
    let parts: Vec<String> = open(&out).parts().map(|p| p.as_str().to_owned()).collect();
    assert_eq!(parts.last().unwrap(), "/ppt/slides/slide2.xml");
}

#[test]
fn a_new_part_is_given_a_type() {
    let source = deck();
    let mut package = open(&source);
    // The extension's own type needs nothing said.
    package
        .set_part(name("/ppt/media/image2.png"), "image/png", vec![1, 2, 3])
        .unwrap();
    assert_eq!(
        package.to_bytes().map(|b| type_list(&b)).unwrap(),
        type_list(&source)
    );
    // Another type, and a name with no extension, need an override.
    package
        .set_part(name("/ppt/slides/slide2.xml"), SLIDE, b"<s/>".to_vec())
        .unwrap();
    package
        .set_part(name("/ppt/blob"), "application/octet-stream", vec![0])
        .unwrap();
    let out = package.to_bytes().unwrap();
    let expected = type_list(&source).replace(
        "</Types>",
        concat!(
            r#"<Override PartName="/ppt/slides/slide2.xml""#,
            r#" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#,
            r#"<Override PartName="/ppt/blob" ContentType="application/octet-stream"/></Types>"#,
        ),
    );
    assert_eq!(type_list(&out), expected);
    let reopened = open(&out);
    assert_eq!(
        reopened.content_type(&name("/ppt/slides/slide2.xml")),
        Some(SLIDE)
    );
    assert_eq!(
        reopened.content_type(&name("/ppt/media/image2.png")),
        Some("image/png")
    );
    // A part that changes its type changes its override.
    let mut package = reopened;
    package
        .set_part(name("/ppt/blob"), "text/plain", vec![0])
        .unwrap();
    let out = package.to_bytes().unwrap();
    assert_eq!(
        type_list(&out),
        expected.replace("application/octet-stream", "text/plain")
    );
}

#[test]
fn removing_a_part_removes_its_relationships_and_type() {
    let source = deck();
    let mut package = open(&source);
    package.remove_part(&name("/ppt/slides/SLIDE1.xml"));
    let out = package.to_bytes().unwrap();
    let kept = names(&out);
    assert!(!kept.iter().any(|n| n.contains("slide1")), "{kept:?}");
    assert_eq!(kept.len(), names(&source).len() - 2);
    assert_eq!(
        type_list(&out),
        type_list(&source).replace(
            &format!(r#"<Override PartName="/ppt/slides/slide1.xml" ContentType="{SLIDE}"/>"#),
            ""
        )
    );
    let reopened = open(&out);
    assert!(reopened.part(&name("/ppt/slides/slide1.xml")).is_err());
    // What pointed at it still does: the markup that names the id is the
    // caller's to change.
    let from_presentation = reopened
        .relationships(Some(&name("/ppt/presentation.xml")))
        .unwrap();
    assert_eq!(from_presentation.len(), 1);
}

#[test]
fn ids_never_collide_with_ones_in_the_file() {
    let source = deck();
    let mut package = open(&source);
    let slide = name("/ppt/slides/slide1.xml");
    let one = package
        .relate(
            Some(&slide),
            "http://example.org/image",
            Target::Part(name("/ppt/media/image1.png")),
        )
        .unwrap();
    let two = package
        .relate(
            Some(&slide),
            "http://example.org/image",
            Target::Part(name("/ppt/media/image1.png")),
        )
        .unwrap();
    let ids: Vec<String> = package
        .relationships(Some(&slide))
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, ["rId1", "rId3", "rId10", one.as_str(), two.as_str()]);
    assert_eq!(
        ids.iter().collect::<std::collections::BTreeSet<_>>().len(),
        5
    );
}

#[test]
fn a_new_relationship_is_written_relative_to_its_source() {
    let source = deck();
    let mut package = open(&source);
    let slide = name("/ppt/slides/slide1.xml");
    let presentation = name("/ppt/presentation.xml");
    let image = name("/ppt/media/image1.png");
    package
        .relate(Some(&slide), "t", Target::Part(image.clone()))
        .unwrap();
    package
        .relate(
            Some(&slide),
            "t",
            Target::Part(name("/ppt/slides/my file#1.xml")),
        )
        .unwrap();
    package
        .relate(
            Some(&slide),
            "t",
            Target::External("https://example.org/?a=1&b=2".into()),
        )
        .unwrap();
    package
        .relate(Some(&presentation), "t", Target::Part(image.clone()))
        .unwrap();
    // A source with no relationships yet gets a part for them.
    let id = package
        .relate(Some(&image), "t", Target::Part(presentation.clone()))
        .unwrap();
    let root = package
        .relate(None, "t", Target::Part(image.clone()))
        .unwrap();
    let out = package.to_bytes().unwrap();
    let written = text(&out, "/ppt/slides/_rels/slide1.xml.rels");
    for target in [
        r#"Target="../media/image1.png"/>"#,
        r#"Target="my%20file%231.xml"/>"#,
        r#"Target="https://example.org/?a=1&amp;b=2" TargetMode="External"/>"#,
    ] {
        assert!(written.contains(target), "{target} in {written}");
    }
    assert!(text(&out, "/ppt/_rels/presentation.xml.rels").contains(r#"Target="media/image1.png""#));
    assert!(text(&out, "/_rels/.rels").contains(r#"Target="ppt/media/image1.png""#));
    let new = text(&out, "/ppt/media/_rels/image1.png.rels");
    assert!(new.contains(r#"Target="../presentation.xml""#), "{new}");
    let reopened = open(&out);
    let from_image = reopened.relationships(Some(&image)).unwrap();
    assert_eq!(from_image[0].id, id);
    assert_eq!(from_image[0].target, Target::Part(presentation));
    let targets: Vec<Target> = reopened
        .relationships(Some(&slide))
        .unwrap()
        .into_iter()
        .map(|r| r.target)
        .collect();
    assert!(targets.contains(&Target::Part(name("/ppt/slides/my file#1.xml"))));
    assert!(reopened
        .relationships(None)
        .unwrap()
        .iter()
        .any(|r| r.id == root));
}

#[test]
fn a_broken_target_is_written_as_it_was() {
    let mut package = open(&deck());
    let slide = name("/ppt/slides/slide1.xml");
    let target = Target::Broken("https://example.org/".to_owned());
    let id = package.relate(Some(&slide), "t", target.clone()).unwrap();
    let out = package.to_bytes().unwrap();
    let written = text(&out, "/ppt/slides/_rels/slide1.xml.rels");
    assert!(
        written.contains(&format!(
            r#"<Relationship Id="{id}" Type="t" Target="https://example.org/"/>"#
        )),
        "{written}"
    );
    let held = open(&out).relationships(Some(&slide)).unwrap();
    assert_eq!(held.last().unwrap().target, target);
}

#[test]
fn what_cannot_be_written_is_refused_when_asked() {
    let mut package = open(&deck());
    for bad in [
        "/[Content_Types].xml",
        "/ppt/a[1].xml",
        "/ppt\\a.xml",
        "/ppt/a.",
    ] {
        assert!(
            matches!(
                PartName::new(bad).and_then(|n| package.set_part(n, "text/plain", Vec::new())),
                Err(OpcError::InvalidEdit { .. } | OpcError::Malformed { .. })
            ),
            "{bad}"
        );
    }
    assert!(package
        .set_part(name("/a.bin"), "text/\u{1}", Vec::new())
        .is_err());
    assert!(package
        .relate(None, "\u{1}", Target::Part(name("/a.bin")))
        .is_err());
    // There is no part to have the relationship.
    assert!(package
        .relate(
            Some(&name("/ppt/absent.xml")),
            "t",
            Target::External("x".into())
        )
        .is_err());
    // A relationships part has none of its own.
    assert!(package
        .relate(
            Some(&name("/_rels/.rels")),
            "t",
            Target::External("x".into())
        )
        .is_err());
    assert_eq!(package.to_bytes().unwrap(), deck());
}

fn file_in(dir: &tempfile::TempDir) -> PathBuf {
    let path = dir.path().join("deck.pptx");
    std::fs::write(&path, deck()).unwrap();
    path
}

fn edited() -> Package {
    let mut package = open(&deck());
    package
        .set_part(name("/ppt/presentation.xml"), MAIN, b"<p>new</p>".to_vec())
        .unwrap();
    package
}

#[test]
fn a_save_replaces_the_file_with_the_checked_package() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_in(&dir);
    let read = FileStamp::of(&path).unwrap();
    let package = edited();
    let stamp = package
        .save(&path, Expect::Unchanged(&read), &|reopened| match reopened
            .part(&name("/ppt/presentation.xml"))
        {
            Ok(bytes) if &*bytes == b"<p>new</p>" => Ok(()),
            other => Err(format!("{other:?}")),
        })
        .unwrap();
    assert_eq!(stamp, FileStamp::of(&path).unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), package.to_bytes().unwrap());
}

#[test]
fn a_failed_check_leaves_the_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_in(&dir);
    let refused = edited().save(&path, Expect::Anything, &|_| Err("not this".to_owned()));
    assert!(
        matches!(&refused, Err(OpcError::NotVerified { why }) if why == "not this"),
        "{refused:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), deck());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_file_changed_since_it_was_read_is_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_in(&dir);
    let read = FileStamp::of(&path).unwrap();
    std::fs::write(&path, b"someone else's").unwrap();
    let refused = edited().save(&path, Expect::Unchanged(&read), &|_| Ok(()));
    assert!(
        matches!(
            refused,
            Err(OpcError::Save(FsError::ExternalModification { .. }))
        ),
        "{refused:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"someone else's");
}

#[test]
fn zip64_reads_and_writes() {
    let source = zip64_zip(&[
        types(),
        deflated("ppt/presentation.xml", b"<p/>"),
        stored("ppt/media/image1.png", b"png"),
    ]);
    let mut package = open(&source);
    assert_eq!(
        &*package.part(&name("/ppt/media/image1.png")).unwrap(),
        b"png"
    );
    package
        .set_part(name("/ppt/presentation.xml"), MAIN, b"<p>64</p>".to_vec())
        .unwrap();
    let out = package.to_bytes().unwrap();
    assert_eq!(text(&out, "/ppt/presentation.xml"), "<p>64</p>");
    assert_eq!(unpacked(&out, "/ppt/media/image1.png"), b"png");
    assert_eq!(lying(&out)[2].packed, lying(&source)[2].packed);

    // More entries than the ordinary end record can count.
    let limits = Limits {
        max_entries: 100_000,
        ..Limits::default()
    };
    let mut package = Package::from_bytes(zip(&[types()]), &limits).unwrap();
    let count = usize::from(u16::MAX) + 10;
    for at in 0..count {
        package
            .set_part(name(&format!("/p/{at}.xml")), "application/xml", vec![1])
            .unwrap();
    }
    let out = package.to_bytes().unwrap();
    // The ZIP64 end record's locator comes right before the end record.
    const LOCATOR: [u8; 4] = [0x50, 0x4b, 0x06, 0x07];
    const END_AND_LOCATOR: usize = 22 + 20;
    assert_eq!(out[out.len() - END_AND_LOCATOR..][..4], LOCATOR);
    let reopened = Package::from_bytes(out, &limits).unwrap();
    assert_eq!(reopened.parts().count(), count);
    assert_eq!(&*reopened.part(&name("/p/65544.xml")).unwrap(), &[1]);
}

/// A part written again, a new one and a new relationship, saved and read
/// back: every other part is as it was.
fn edited_deck_saves(mut package: Package, names: &[PartName], deck: usize) {
    let slide = names
        .iter()
        .find(|n| n.as_str().starts_with("/ppt/slides/slide"))
        .unwrap_or_else(|| panic!("deck {deck}: no slide"));
    let held: Vec<(PartName, Vec<u8>)> = names
        .iter()
        .map(|n| (n.clone(), package.part(n).unwrap().into_owned()))
        .collect();
    let kind = package.content_type(slide).unwrap().to_owned();
    let bytes = package.part(slide).unwrap().into_owned();
    package.set_part(slide.clone(), &kind, bytes).unwrap();
    let added = name("/ppt/added/part.bin");
    package
        .set_part(added.clone(), "application/octet-stream", vec![1, 2, 3])
        .unwrap();
    let id = package
        .relate(
            Some(slide),
            "http://example.org/added",
            Target::Part(added.clone()),
        )
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deck.pptx");
    package
        .save(&path, Expect::Nothing, &|_| Ok(()))
        .unwrap_or_else(|e| panic!("deck {deck}: {e}"));
    let saved = open(&std::fs::read(&path).unwrap());
    let rels = slide.as_str().replace("/slides/", "/slides/_rels/") + ".rels";
    for (name, bytes) in held {
        if name.as_str() != rels {
            assert!(
                *saved.part(&name).unwrap() == *bytes,
                "deck {deck}: a part differs"
            );
        }
    }
    assert!(saved
        .relationships(Some(slide))
        .unwrap()
        .iter()
        .any(|r| r.id == id && r.target == Target::Part(added.clone())));
}

/// Every deck of the private reference folder opens, and is written back as
/// it was. `KERN_REFERENCE_DIR` names the folder.
#[test]
#[ignore = "needs the private reference folder"]
fn every_reference_deck_round_trips() {
    let Some(folder) = std::env::var_os("KERN_REFERENCE_DIR") else {
        eprintln!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let mut folders = vec![PathBuf::from(folder)];
    let (mut whole, mut parts, mut refused) = (0, 0, 0);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "pptx" && e != "pptm") {
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let package = match Package::from_bytes(bytes.clone(), &Limits::default()) {
                Ok(package) => package,
                Err(OpcError::Encrypted) => {
                    refused += 1;
                    continue;
                }
                Err(e) => panic!("deck {whole}: {e}"),
            };
            let out = package.to_bytes().unwrap();
            assert!(out == bytes, "deck {whole} differs");
            let names: Vec<PartName> = package.parts().cloned().collect();
            for part in &names {
                let xml = package
                    .content_type(part)
                    .is_some_and(|t| t.ends_with("xml"));
                if xml {
                    let source = package.part(part).unwrap().into_owned();
                    let tree =
                        kernkraft_opc::XmlDoc::parse(source.as_slice().into(), &Limits::default())
                            .unwrap_or_else(|e| panic!("deck {whole}: {e}"));
                    assert!(tree.to_bytes() == source, "deck {whole}: a part differs");
                    parts += 1;
                }
                // Reading every list of relationships.
                package.relationships(Some(part)).unwrap();
            }
            package.relationships(None).unwrap();
            edited_deck_saves(package, &names, whole);
            whole += 1;
        }
    }
    eprintln!("{whole} decks, {parts} XML parts, {refused} password protected");
    assert!(whole > 0);
}

/// A name outside ASCII breaks section 7.3.3, and programs write one anyway,
/// some in the old MS-DOS code page.
#[test]
fn a_replaced_entry_keeps_its_name_as_it_is_written() {
    let mut source = zip(&[types(), deflated("ppt/cafX.xml", b"<a/>")]);
    // 0x82 is an accented e in code page 437 and nothing in UTF-8.
    let at: Vec<usize> = source
        .windows(8)
        .enumerate()
        .filter(|(_, w)| *w == b"cafX.xml")
        .map(|(at, _)| at + 3)
        .collect();
    assert_eq!(at.len(), 2, "the local header and the central directory");
    for at in at {
        source[at] = 0x82;
    }
    let mut package = open(&source);
    let part = package.parts().next().unwrap().clone();
    package
        .set_part(part, "application/xml", b"<b/>".to_vec())
        .unwrap();
    let out = package.to_bytes().unwrap();
    let held = out.windows(8).filter(|w| *w == b"caf\x82.xml").count();
    assert_eq!(held, 2);
}
