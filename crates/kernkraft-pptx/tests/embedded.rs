// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Embedded objects taken out as the files they were made from.

#![allow(clippy::unwrap_used)]

mod common;

use common::{Builder, Slide};
use kernkraft_opc::cfb::{self, Item};
use kernkraft_pptx::{EmbeddedFile, SlideId};

const SLIDE: SlideId = SlideId(256);
const OLE: &str = "http://schemas.openxmlformats.org/presentationml/2006/ole";

fn frame(id: u32, program: &str, related: &str) -> String {
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Object\"/><p:cNvGraphicFramePr/>\
         <p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"1270000\"/></p:xfrm>\
         <a:graphic><a:graphicData uri=\"{OLE}\"><p:oleObj progId=\"{program}\" r:id=\"{related}\"><p:embed/>\
         </p:oleObj></a:graphicData></a:graphic></p:graphicFrame>"
    )
}

fn stream(name: &str, data: &[u8]) -> Item {
    Item::Stream {
        name: name.to_owned(),
        data: data.to_vec(),
    }
}

/// An `Ole10Native` stream as the object packager writes one.
fn packaged(label: &str, data: &[u8]) -> Vec<u8> {
    let mut body = vec![2, 0];
    for text in [label, "C:\\Users\\me\\notes.txt"] {
        body.extend(text.as_bytes());
        body.push(0);
    }
    body.extend(0x0003_0000_u32.to_le_bytes());
    for held in [b"C:\\Temp\\notes.txt\0".as_slice(), data] {
        body.extend(u32::try_from(held.len()).unwrap().to_le_bytes());
        body.extend(held);
    }
    let mut out = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
    out.extend(body);
    out
}

#[test]
fn each_kind_of_embedded_object_is_taken_out_as_its_file() {
    let objects: [(&str, &str, Vec<u8>); 5] = [
        (
            "Package",
            "bin",
            cfb::write(&[stream(
                "\u{1}Ole10Native",
                &packaged("..\\..\\notes.txt", b"hello"),
            )])
            .unwrap(),
        ),
        (
            "Excel.Sheet.12",
            "bin",
            cfb::write(&[stream("Package", b"PK sheet")]).unwrap(),
        ),
        (
            "Word.Document.8",
            "bin",
            cfb::write(&[stream("WordDocument", b"words")]).unwrap(),
        ),
        (
            "AcroExch.Document.DC",
            "bin",
            cfb::write(&[stream("CONTENTS", b"%PDF-1.7")]).unwrap(),
        ),
        ("Excel.Sheet.12", "xlsx", b"PK whole".to_vec()),
    ];
    let mut slide = Slide::with("");
    let mut builder_parts = Vec::new();
    for (index, (program, extension, bytes)) in objects.iter().enumerate() {
        let number = index + 1;
        let related = format!("rId{}", number + 1);
        slide.shapes.push_str(&frame(
            u32::try_from(number).unwrap() + 1,
            program,
            &related,
        ));
        slide.rels.push((
            related,
            "oleObject".to_owned(),
            format!("../embeddings/object{number}.{extension}"),
        ));
        builder_parts.push((
            format!("ppt/embeddings/object{number}.{extension}"),
            bytes.clone(),
        ));
    }
    let mut builder = Builder::new(vec![slide]);
    builder.parts = builder_parts;
    let deck = builder.open();
    let taken = |shape| deck.embedded_file(SLIDE, shape).unwrap();
    let named = |shape| {
        let EmbeddedFile { name, bytes, .. } = taken(shape);
        (name, bytes)
    };
    assert_eq!(named(2), ("notes.txt".to_owned(), b"hello".to_vec()));
    assert_eq!(named(3), ("object2.xlsx".to_owned(), b"PK sheet".to_vec()));
    assert_eq!(named(4), ("object3.doc".to_owned(), objects[2].2.clone()));
    assert_eq!(named(5), ("object4.pdf".to_owned(), b"%PDF-1.7".to_vec()));
    assert_eq!(named(6), ("object5.xlsx".to_owned(), b"PK whole".to_vec()));
    assert_eq!(taken(2).program, "Package");
    assert!(deck.embedded_file(SLIDE, 99).is_err());
}
