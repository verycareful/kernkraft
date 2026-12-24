// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Books built in the tests, laid out as EPUB 3.3 section 4 says, or less
//! well where a test is about that.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use kernkraft_epub::{Block, Book, Limits};
use kernkraft_fs::{Expect, NoProgress};
use kernkraft_opc::Archive;
use tempfile::TempDir;

pub const CONTAINER: &str = "<?xml version=\"1.0\"?><container version=\"1.0\" \
    xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles>\
    <rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/>\
    </rootfiles></container>";

pub const HEAD: &str = "<?xml version='1.0' encoding='utf-8'?>\n<!DOCTYPE html>\n\
    <html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\">\
    <head><title>c</title><link rel=\"stylesheet\" href=\"s.css\"/></head>\n<body epub:type=\"bodymatter\">";
pub const TAIL: &str = "</body>\n</html>\n";

pub fn xhtml(body: &str) -> String {
    format!("{HEAD}{body}{TAIL}")
}

/// A book of EPUB 2 with an NCX and the chapters given, as `(file, body)`.
pub fn entries(chapters: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    let manifest: String = chapters
        .iter()
        .enumerate()
        .map(|(i, (file, _))| {
            format!("<item id=\"c{i}\" href=\"{file}\" media-type=\"application/xhtml+xml\"/>")
        })
        .collect();
    let spine: String = (0..chapters.len())
        .map(|i| format!("<itemref idref=\"c{i}\"/>"))
        .collect();
    let opf = format!(
        "<?xml version=\"1.0\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"2.0\" \
         unique-identifier=\"id\">\n<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <dc:title>Test Book</dc:title><dc:identifier id=\"id\">x</dc:identifier>\
         <dc:language>en</dc:language></metadata>\n\
         <manifest><item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>{manifest}</manifest>\n\
         <spine toc=\"ncx\">{spine}</spine>\n</package>"
    );
    let points: String = chapters
        .iter()
        .enumerate()
        .map(|(i, (file, _))| {
            format!(
                "<navPoint id=\"n{i}\" playOrder=\"{}\"><navLabel><text>Label {i}</text></navLabel>\
                 <content src=\"{file}\"/></navPoint>\n",
                i + 1
            )
        })
        .collect();
    let ncx = format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE ncx PUBLIC \"-//NISO//DTD ncx 2005-1//EN\" \
         \"http://www.daisy.org/z3986/2005/ncx-2005-1.dtd\">\n\
         <ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\"><navMap>\n{points}</navMap></ncx>"
    );
    let mut entries = vec![
        ("mimetype".to_owned(), b"application/epub+zip".to_vec()),
        ("META-INF/container.xml".to_owned(), CONTAINER.into()),
        ("OEBPS/content.opf".to_owned(), opf.into_bytes()),
        ("OEBPS/toc.ncx".to_owned(), ncx.into_bytes()),
    ];
    entries.extend(
        chapters
            .iter()
            .map(|(file, body)| (format!("OEBPS/{file}"), xhtml(body).into_bytes())),
    );
    entries
}

pub fn archive_of(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut archive = Archive::empty(&Limits::default());
    for (name, data) in entries {
        archive.set(name, data.clone());
    }
    archive.to_bytes(Some("mimetype")).unwrap()
}

/// A book on disk.
pub struct Fixture {
    pub dir: TempDir,
    pub path: PathBuf,
}

pub fn written(entries: &[(String, Vec<u8>)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.epub");
    std::fs::write(&path, archive_of(entries)).unwrap();
    Fixture { dir, path }
}

pub fn open(path: &Path) -> Book {
    Book::open(path, &Limits::default(), &NoProgress).expect("the book opens")
}

/// A book of one chapter with this body, open.
pub fn one(body: &str) -> (Fixture, Book) {
    let fixture = written(&entries(&[("ch.xhtml", body)]));
    let book = open(&fixture.path);
    (fixture, book)
}

pub fn entry(path: &Path, name: &str) -> Vec<u8> {
    let archive = Archive::open(path, &Limits::default(), &NoProgress).unwrap();
    archive.read(name).unwrap().into_owned()
}

pub fn text_entry(path: &Path, name: &str) -> String {
    String::from_utf8(entry(path, name)).unwrap()
}

pub fn texts(blocks: &[Block]) -> Vec<String> {
    blocks.iter().map(|b| b.text.clone()).collect()
}

pub fn chapter_id(book: &Book, at: usize) -> String {
    book.chapters()[at].id.clone()
}

pub fn blocks(book: &Book, at: usize) -> Vec<Block> {
    book.blocks(&chapter_id(book, at)).unwrap()
}

pub fn write_bytes(path: &Path, bytes: &[u8]) {
    kernkraft_fs::write_bytes_atomic(path, Expect::Anything, bytes).unwrap();
}
