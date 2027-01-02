// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Hostile and foreign files: an error, never a panic or unbounded memory.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{compound, deflated, rels, stored, types, zip, Item, DEFLATE};
use kernkraft_opc::{Limits, OpcError, Package, PartName, XmlDoc};
use std::sync::Arc;

const MIB: u32 = 1024 * 1024;

fn refuse(bytes: Vec<u8>, limits: &Limits) -> OpcError {
    Package::from_bytes(bytes, limits).map(|_| ()).unwrap_err()
}

fn too_large(bytes: Vec<u8>, limits: &Limits) -> &'static str {
    match refuse(bytes, limits) {
        OpcError::TooLarge { what } => what,
        other => panic!("{other}"),
    }
}

/// An entry whose headers declare `size` bytes and whose data is not DEFLATE
/// at all: anything that unpacked it would fail in another way.
fn declaring(name: &str, size: u32) -> Item {
    Item {
        name: name.into(),
        method: DEFLATE,
        data: vec![0xFF; 1024],
        crc: 0,
        size,
    }
}

#[test]
fn a_zip_bomb_is_refused_before_it_is_unpacked() {
    let limits = Limits::default();
    let ratio = zip(&[types(), declaring("a.xml", 100 * MIB)]);
    assert_eq!(too_large(ratio, &limits), "compression ratio");
    let total = zip(&[types(), declaring("a.xml", 600), declaring("b.xml", 600)]);
    let small = Limits {
        max_total: 1500,
        ..Limits::default()
    };
    assert_eq!(too_large(total, &small), "unpacked size");
    let part = zip(&[types(), declaring("a.xml", 600)]);
    let small = Limits {
        max_part: 500,
        ..Limits::default()
    };
    assert_eq!(too_large(part, &small), "part size");
    let few = Limits {
        max_entries: 1,
        ..Limits::default()
    };
    let two = zip(&[types(), stored("a.xml", b"a")]);
    assert_eq!(too_large(two, &few), "number of entries");
}

#[test]
fn a_small_package_may_compress_far_beyond_the_ratio() {
    let zeros = vec![0u8; MIB as usize];
    let bytes = zip(&[types(), deflated("a.xml", &zeros)]);
    let package = Package::from_bytes(bytes, &Limits::default()).unwrap();
    let part = package.part(&PartName::new("/a.xml").unwrap()).unwrap();
    assert_eq!(part.len(), zeros.len());
}

#[test]
fn a_part_that_is_not_what_its_headers_say_is_malformed() {
    let name = PartName::new("/a.xml").unwrap();
    let body = [7u8; 4096];
    let lies: [fn(&mut Item); 4] = [
        |i| i.size = 10,
        |i| i.size = 5000,
        |i| i.crc ^= 1,
        |i| i.data.truncate(3),
    ];
    for lie in lies {
        let mut item = deflated("a.xml", &body);
        lie(&mut item);
        let package = Package::from_bytes(zip(&[types(), item]), &Limits::default()).unwrap();
        assert!(matches!(
            package.part(&name),
            Err(OpcError::Malformed { .. })
        ));
    }
}

#[test]
fn entry_named_with_dot_dot_is_malformed() {
    for bad in [
        "../evil.xml",
        "ppt/../../evil.xml",
        "ppt/./a.xml",
        "/abs.xml",
        "a//b.xml",
    ] {
        let bytes = zip(&[types(), stored(bad, b"x")]);
        let err = refuse(bytes, &Limits::default());
        assert!(matches!(err, OpcError::Malformed { .. }), "{bad}: {err}");
    }
}

#[test]
fn duplicate_entry_names_are_malformed() {
    for second in ["a.xml", "A.XML"] {
        let bytes = zip(&[types(), stored("a.xml", b"1"), stored(second, b"2")]);
        let err = refuse(bytes, &Limits::default());
        assert!(matches!(err, OpcError::Malformed { .. }), "{second}: {err}");
    }
}

#[test]
fn old_ppt_and_encrypted_are_told_apart() {
    let limits = Limits::default();
    assert!(matches!(
        refuse(compound("PowerPoint Document"), &limits),
        OpcError::OldOfficeFormat
    ));
    // An encrypted package with nothing to say how is damaged.
    assert!(matches!(
        refuse(compound("EncryptedPackage"), &limits),
        OpcError::Malformed { .. }
    ));
    for cut in [8, 100, 512, 1100] {
        let mut bytes = compound("EncryptedPackage");
        bytes.truncate(cut);
        assert!(
            matches!(refuse(bytes, &limits), OpcError::Malformed { .. }),
            "{cut}"
        );
    }
}

#[test]
fn what_is_not_a_package_is_refused() {
    let limits = Limits::default();
    for bytes in [
        Vec::new(),
        b"%PDF-1.7".to_vec(),
        zip(&[stored("a.xml", b"x")]),
    ] {
        assert!(matches!(refuse(bytes, &limits), OpcError::NotAPackage));
    }
}

#[test]
fn broken_type_lists_and_relationships_are_malformed() {
    let limits = Limits::default();
    let deep = "<a>".repeat(100_000);
    let dtd = r#"<!DOCTYPE Types [<!ENTITY a "aaaa">]><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">&a;</Types>"#;
    for types in ["<Types", "<Other/>", dtd] {
        let bytes = zip(&[deflated("[Content_Types].xml", types.as_bytes())]);
        assert!(matches!(refuse(bytes, &limits), OpcError::Malformed { .. }));
    }
    let twice = |second: &str| {
        let body = format!(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="XML" ContentType="{second}"/></Types>"#
        );
        zip(&[deflated("[Content_Types].xml", body.as_bytes())])
    };
    assert!(Package::from_bytes(twice("application/xml"), &limits).is_ok());
    assert!(matches!(
        refuse(twice("text/plain"), &limits),
        OpcError::Malformed { .. }
    ));
    let one = r#"<Relationship Id="r" Type="t" Target="a.xml"/>"#;
    let cases = [
        rels(&one.repeat(2)),
        rels(r#"<Relationship Type="t" Target="a.xml"/>"#),
        rels(r#"<Relationship Id="r" Target="a.xml"/>"#),
        rels(r#"<Relationship Id="r" Type="t"/>"#),
        rels(r#"<Relationship Id="r" Type="t" Target="a.xml" TargetMode="Elsewhere"/>"#),
    ];
    for body in cases {
        let bytes = zip(&[types(), deflated("_rels/.rels", body.as_bytes())]);
        let package = Package::from_bytes(bytes, &limits).unwrap();
        let answer = package.relationships(None);
        assert!(
            matches!(answer, Err(OpcError::Malformed { .. })),
            "{body:.80}"
        );
    }
    // Deep enough to overflow a parser that recurses once a level.
    let bytes = zip(&[deflated("[Content_Types].xml", deep.as_bytes())]);
    assert_eq!(too_large(bytes, &limits), "XML depth");
    let bytes = zip(&[types(), deflated("_rels/.rels", deep.as_bytes())]);
    let package = Package::from_bytes(bytes, &limits).unwrap();
    assert!(matches!(
        package.relationships(None),
        Err(OpcError::TooLarge { what: "XML depth" })
    ));
}

#[test]
fn cut_at_every_1000th_byte_never_panics() {
    // Text that does not repeat, so the file stays long enough to cut often.
    let mut seed = 1u32;
    let noise: Vec<u8> = (0..60_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as u8
        })
        .collect();
    let root = rels(r#"<Relationship Id="r" Type="t" Target="a.bin"/>"#);
    let whole = zip(&[
        types(),
        deflated("_rels/.rels", root.as_bytes()),
        deflated("a.bin", &noise),
        stored("b.bin", &noise),
    ]);
    assert!(whole.len() > 100_000);
    for end in (0..whole.len()).step_by(1000) {
        if let Ok(package) = Package::from_bytes(whole[..end].to_vec(), &Limits::default()) {
            let names: Vec<PartName> = package.parts().cloned().collect();
            for n in names {
                let _ = package.part(&n);
                let _ = package.relationships(Some(&n));
            }
        }
    }
}

#[test]
fn more_elements_than_the_limit_are_refused() {
    let xml = format!("<a>{}</a>", "<b/>".repeat(10));
    let limits = Limits {
        max_xml_elements: 5,
        ..Limits::default()
    };
    assert!(matches!(
        XmlDoc::parse(Arc::from(xml.into_bytes()), &limits),
        Err(OpcError::TooLarge {
            what: "XML elements"
        })
    ));
}
