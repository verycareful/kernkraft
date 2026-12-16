// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tests of text editing (`src/edit_text/`). Files are written by
//! `pdf_fixture`, byte by byte; each test's expectations come from how its
//! content is built and from ISO 32000-1 (9.4), never from a run.
//!
//! The text is set in Courier, 600 units a glyph, so at 10 points each
//! glyph advances 6 points.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

#[path = "../pdf_fixture/mod.rs"]
mod pdf_fixture;

mod add;
mod bidi;
mod edit;
mod editability;
mod face;
mod form;
mod kept;
mod language;
mod layout_tables;
mod remove;
mod rotated;
mod session;
mod shaping;
mod tagged;

use kernkraft_fs::NoProgress;
use kernkraft_pdf::text::TextPage;

pub use pdf_fixture::*;

/// The page object and its first content stream.
pub const PAGE: u32 = 10;
pub const CONTENT: u32 = 11;
pub const COURIER: &[u8] =
    b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>";

/// A one-page document whose font `F1` is Courier. `fonts` is added to the
/// font resources, `entries` to the page, `contents` is the page's
/// `Contents` entry (a reference to object 11 when `None`), and `extra`
/// are objects beside; object 11 holds `content`.
pub fn build(
    content: &str,
    fonts: &str,
    entries: &str,
    contents: Option<&str>,
    extra: &[(u32, &[u8])],
) -> Fixture {
    assemble("", content, fonts, entries, contents, extra)
}

/// A one-page document with `content` whose catalog has `entries` too.
pub fn build_with_catalog(content: &str, entries: &str) -> Fixture {
    assemble(entries, content, "", "", None, &[])
}

fn assemble(
    catalog: &str,
    content: &str,
    fonts: &str,
    entries: &str,
    contents: Option<&str>,
    extra: &[(u32, &[u8])],
) -> Fixture {
    let contents = contents.unwrap_or("11 0 R");
    let mut objects: Vec<(u32, Vec<u8>)> = vec![
        (
            1,
            format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into_bytes(),
        ),
        (
            2,
            format!(
                "<< /Type /Pages /Kids [{PAGE} 0 R] /Count 1 /MediaBox [0 0 612 792] \
                 /Resources << /Font << /F1 60 0 R {fonts} >> >> >>"
            )
            .into_bytes(),
        ),
        (3, b"<< /Producer (kernkraft tests) >>".to_vec()),
        (
            PAGE,
            format!("<< /Type /Page /Parent 2 0 R /Contents {contents} {entries} >>").into_bytes(),
        ),
        (CONTENT, stream("", content.as_bytes())),
        (60, COURIER.to_vec()),
    ];
    for (number, body) in extra {
        objects.push((*number, body.to_vec()));
    }
    table_file(&borrowed(&objects), "/Root 1 0 R /Info 3 0 R")
}

/// A one-page document with `content`.
pub fn one_page(content: &str) -> Fixture {
    build(content, "", "", None, &[])
}

pub fn text_of(fixture: &Fixture) -> TextPage {
    fixture
        .open()
        .text_page(1, &NoProgress)
        .expect("the text is read")
}

/// The PDF files of `testdata/`, each with the password that opens it: the
/// sample, the tagged page and the encryption fixtures (their user
/// passwords are written in the crypt tests).
pub fn testdata_documents() -> Vec<(std::path::PathBuf, kernkraft_pdf::doc::Document)> {
    const PASSWORDS: [&str; 3] = ["", "user", "p\u{e4}ssw\u{f6}rd\u{20ac}"];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let mut paths = vec![root.join("kern-sample.pdf"), root.join("tagged.pdf")];
    let mut encrypted: Vec<_> = std::fs::read_dir(root.join("encrypted"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "pdf"))
        .collect();
    encrypted.sort();
    paths.extend(encrypted);
    paths
        .into_iter()
        .map(|path| {
            let document = PASSWORDS
                .iter()
                .find_map(|password| {
                    kernkraft_pdf::doc::Document::open(&path, &OPTIONS, password).ok()
                })
                .unwrap_or_else(|| panic!("{} opens", path.display()));
            (path, document)
        })
        .collect()
}
