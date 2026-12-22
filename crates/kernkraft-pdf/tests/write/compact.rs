// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What makes a compacted copy small (`write/mod.rs`, `write/objects.rs`):
//! object streams whatever the source had, and streams without a filter
//! deflated; and what it leaves as it was.

use super::encrypted::{check, CONTENT, FIXTURES, TITLE};
use super::*;
use kernkraft_pdf::doc::{ObjectBuilder, Origin};
use kernkraft_pdf::file::{Location, SectionForm, Version, XrefEntry};
use kernkraft_pdf::syntax::Dictionary;

/// The streams of [`streams`].
const TEXT: u32 = 11;
const SHORT: u32 = 12;
const FILTERED: u32 = 13;
const EXTERNAL: u32 = 14;
const PARAMETERS: u32 = 15;
const METADATA: u32 = 16;
const PART_METADATA: u32 = 17;

/// The object of [`pages_document`] nothing refers to, and as many pages as
/// its numbering has room for below it.
const UNREACHED: u32 = 50;
const PAGES: u32 = 20;

/// Data that deflates well.
fn repetitive() -> Vec<u8> {
    b"0 0 m 10 10 l S\n".repeat(100)
}

/// A page with one stream of each kind that compacting tells apart.
fn streams() -> Fixture {
    let data = repetitive();
    let objects: Vec<(u32, Vec<u8>)> = vec![
        (
            1,
            b"<< /Type /Catalog /Pages 2 0 R /Metadata 16 0 R >>".to_vec(),
        ),
        (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec()),
        (
            3,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 11 0 R \
              /Metadata 17 0 R /Kept [12 0 R 13 0 R 14 0 R 15 0 R] >>"
                .to_vec(),
        ),
        (TEXT, stream("/Kind /Text", &data)),
        (SHORT, stream("", b"q Q")),
        // The `>` ends hexadecimal data (7.4.2).
        (
            FILTERED,
            stream(
                "/Filter /ASCIIHexDecode",
                &[&b"00".repeat(800)[..], b">"].concat(),
            ),
        ),
        (EXTERNAL, stream("/F (elsewhere.bin)", &data)),
        (
            PARAMETERS,
            stream("/DecodeParms << /Predictor 12 /Columns 4 >>", &data),
        ),
        (METADATA, stream("/Type /Metadata /Subtype /XML", &data)),
        (
            PART_METADATA,
            stream("/Type /Metadata /Subtype /XML", &data),
        ),
    ];
    table_file(&borrowed(&objects), "/Root 1 0 R")
}

fn is_compressed(document: &Document, number: u32) -> bool {
    matches!(
        document.file().entry(number),
        Some(XrefEntry::Compressed { .. })
    )
}

/// The bytes of object `number` inside the object stream it lies in.
fn packed_bytes(document: &Document, number: u32) -> Vec<u8> {
    let object = document.required(id(number)).unwrap();
    let Origin::File {
        location: Location::ObjectStream { stream, .. },
        ..
    } = object.origin
    else {
        panic!("{number}: {:?}", object.origin);
    };
    let span = object.object().unwrap().span().unwrap();
    let stream = document
        .file()
        .object_stream(stream, &mut kernkraft_pdf::Diagnostics::new())
        .unwrap();
    let data = stream.data().unwrap();
    data[span.start as usize..span.end as usize].to_vec()
}

fn data(document: &Document, number: u32) -> Vec<u8> {
    let object = document.required(id(number)).unwrap();
    document
        .decode_stream(id(number), object.stream().unwrap(), 1 << 16)
        .unwrap()
        .data
        .into_owned()
}

fn filter(document: &Document, number: u32) -> Option<Object> {
    let object = document.required(id(number)).unwrap();
    object.stream().unwrap().dictionary.get(b"Filter").cloned()
}

/// A file with a cross-reference table gets object streams: every object
/// that is not a stream goes in one, as the bytes it was read from.
#[test]
fn a_table_file_is_packed() {
    let objects = pages_document(PAGES);
    let fixture = table_file(&borrowed(&objects), "/Root 1 0 R /Info 3 0 R");
    let (bytes, reopened) = compacted(&fixture.open(), "");
    assert_eq!(reopened.file().sections().len(), 1);
    assert_eq!(reopened.file().sections()[0].form(), SectionForm::Stream);
    for (number, body) in &objects {
        if *number == UNREACHED {
            // Not written; its number is free for the writer's own streams.
            let there = reopened.object(id(UNREACHED)).unwrap();
            assert!(there.is_none_or(|object| object.stream().is_some()));
            continue;
        }
        if body.ends_with(b"endstream") {
            assert!(!is_compressed(&reopened, *number), "{number}");
        } else {
            assert_eq!(&packed_bytes(&reopened, *number), body, "{number}");
        }
    }
    assert!(bytes.len() < fixture.bytes.len());
    assert_eq!(reopened.page_count().unwrap(), PAGES);
    let found = reopened.diagnostics();
    assert!(found.is_empty(), "{found:?}");
}

/// In a file that has object streams, an object that lies directly in the
/// file goes in one too.
#[test]
fn direct_objects_of_a_file_with_object_streams_are_packed() {
    let objects = pages_document(PAGES);
    let (compressed, plain): (Vec<_>, Vec<_>) =
        objects.into_iter().partition(|(number, _)| *number <= 2);
    let fixture = stream_file(&borrowed(&plain), &borrowed(&compressed), "/Root 1 0 R");
    let (bytes, reopened) = compacted(&fixture.open(), "");
    let (_, page) = plain.iter().find(|(number, _)| *number == 10).unwrap();
    assert_eq!(&packed_bytes(&reopened, 10), page);
    assert!(bytes.len() < fixture.bytes.len());
}

/// A stream without a filter is deflated, its other entries kept, and
/// decodes to what it was.
#[test]
fn unfiltered_streams_are_deflated() {
    let (bytes, reopened) = compacted(&streams().open(), "");
    for number in [TEXT, PART_METADATA] {
        assert_eq!(filter(&reopened, number), Some(name("FlateDecode")));
        assert_eq!(data(&reopened, number), repetitive());
    }
    let text = reopened.required(id(TEXT)).unwrap();
    assert_eq!(
        text.stream().unwrap().dictionary.get(b"Kind"),
        Some(&name("Text"))
    );
    assert!(bytes.len() < streams().bytes.len());
    let found = reopened.diagnostics();
    assert!(found.is_empty(), "{found:?}");
}

/// Streams that must keep their data as stored, or would grow, are the
/// bytes the source has.
#[test]
fn other_streams_are_copied_byte_for_byte() {
    let fixture = streams();
    let (bytes, reopened) = compacted(&fixture.open(), "");
    for number in [SHORT, FILTERED, EXTERNAL, PARAMETERS, METADATA] {
        assert_eq!(
            file_bytes(&reopened, &bytes, id(number)),
            fixture.object_bytes(number),
            "object {number}"
        );
    }
}

/// Object streams need PDF 1.5: an older version is raised to it and a
/// newer one kept. A rewrite, which has a table here, keeps both.
#[test]
fn the_version_is_at_least_1_5() {
    for (source, copy) in [
        ("1.3", (1, 5)),
        ("1.5", (1, 5)),
        ("1.7", (1, 7)),
        ("2.0", (2, 0)),
    ] {
        let mut bytes = streams().bytes;
        bytes[5..8].copy_from_slice(source.as_bytes());
        let document = Document::from_bytes(bytes, &OPTIONS, "").unwrap();
        let (major, minor) = copy;
        assert_eq!(
            compacted(&document, "").1.file().version(),
            Version { major, minor },
            "{source}"
        );
        assert_eq!(
            rewritten(&document, "").1.file().version(),
            document.file().version(),
            "{source}"
        );
    }
}

/// A rewrite keeps the table and the streams as they were.
#[test]
fn a_rewrite_keeps_the_form() {
    let fixture = streams();
    let (bytes, reopened) = rewritten(&fixture.open(), "");
    assert_eq!(reopened.file().sections()[0].form(), SectionForm::Table);
    for number in [1, 2, 3, TEXT, PART_METADATA] {
        assert_eq!(
            file_bytes(&reopened, &bytes, id(number)),
            fixture.object_bytes(number)
        );
    }
}

/// 7.5.7: the encryption dictionary stays outside object streams; the
/// strings of the objects packed are readable with the password.
#[test]
fn encrypted_files_are_packed() {
    for (fixture, password) in FIXTURES {
        let source = Document::from_bytes(encrypted_fixture(fixture), &OPTIONS, password).unwrap();
        let (_, reopened) = compacted(&source, password);
        let reference = |key: &[u8]| match reopened.trailer().get(key).map(Object::value) {
            Some(Value::Reference(id)) => Some(id.number),
            _ => None,
        };
        let info = reference(b"Info").unwrap();
        assert!(is_compressed(&reopened, info), "{fixture}");
        if let Some(encrypt) = reference(b"Encrypt") {
            assert!(!is_compressed(&reopened, encrypt), "{fixture}");
        }
        check(&reopened, fixture);
    }
}

/// A file that encrypts strings and not streams keeps its strings out of
/// object streams, where nothing would encrypt them, edited ones too.
#[test]
fn strings_never_lose_their_encryption() {
    let mut bytes = encrypted_fixture("aes-256");
    let method = b"/StmF /StdCF";
    let at = bytes
        .windows(method.len())
        .position(|window| window == method)
        .unwrap();
    // The page content was encrypted and is now read as it is stored; only
    // the strings matter here.
    bytes.splice(at..at + method.len(), b"/StmF /Identity".iter().copied());
    let source = Document::from_bytes(bytes, &OPTIONS, "user").unwrap();
    let Some(Value::Reference(info)) = source.trailer().get(b"Info").map(Object::value) else {
        panic!("no Info");
    };
    let mut dictionary = Dictionary::new();
    dictionary.insert(Name::new(b"Title".as_slice()), string(TITLE));
    let mut builder = ObjectBuilder::new(&source);
    builder.set(*info, Object::new(Value::Dictionary(dictionary)));
    let edited = source.apply(builder.finish()).unwrap();
    for document in [&source, &edited] {
        let (_, reopened) = compacted(document, "user");
        assert!(!is_compressed(&reopened, info.number));
        assert_eq!(
            reopened.info().unwrap().unwrap().get(b"Title"),
            Some(&string(TITLE))
        );
    }
}

/// A stream an encrypted file stores without a filter is deflated before
/// it is encrypted.
#[test]
fn an_encrypted_stream_is_deflated() {
    for fixture in ["rc4-128", "aes-128", "aes-256"] {
        let source = Document::from_bytes(encrypted_fixture(fixture), &OPTIONS, "user").unwrap();
        let mut builder = ObjectBuilder::new(&source);
        let added = builder
            .add_stream(
                Dictionary::new(),
                CONTENT.repeat(50),
                kernkraft_pdf::doc::StreamEncoding::AsGiven,
            )
            .unwrap();
        builder.set_trailer(
            Name::new(b"Extra".as_slice()),
            Some(Object::new(Value::Reference(added))),
        );
        let edited = source.apply(builder.finish()).unwrap();
        // Written once as it is, so that the stream compacted is one the
        // file holds encrypted.
        let (_, stored) = rewritten(&edited, "user");
        for document in [&edited, &stored] {
            let (_, reopened) = compacted(document, "user");
            assert_eq!(
                filter(&reopened, added.number),
                Some(name("FlateDecode")),
                "{fixture}"
            );
            assert_eq!(
                data(&reopened, added.number),
                CONTENT.repeat(50),
                "{fixture}"
            );
        }
    }
}

/// The cross-reference of many objects in a row, whose offsets rise evenly,
/// is written as differences between rows (7.4.4.4), and reads back.
#[test]
fn a_long_cross_reference_is_predicted() {
    const STREAMS: u32 = 500;
    const FIRST: u32 = 3;
    let kept: String = (FIRST..FIRST + STREAMS)
        .map(|number| format!("{number} 0 R "))
        .collect();
    let mut objects = vec![
        (
            1,
            format!("<< /Type /Catalog /Pages 2 0 R /Kept [{kept}] >>").into_bytes(),
        ),
        (2, b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec()),
    ];
    objects.extend((FIRST..FIRST + STREAMS).map(|number| (number, stream("", b"q Q"))));
    let fixture = table_file(&borrowed(&objects), "/Root 1 0 R");
    let predicted = |bytes: &[u8]| bytes.windows(10).any(|window| window == b"/Predictor");
    let (bytes, reopened) = compacted(&fixture.open(), "");
    assert!(predicted(&bytes));
    for number in FIRST..FIRST + STREAMS {
        assert_eq!(data(&reopened, number), b"q Q");
    }
    let found = reopened.diagnostics();
    assert!(found.is_empty(), "{found:?}");
    assert!(!predicted(&rewritten(&fixture.open(), "").0));
}
