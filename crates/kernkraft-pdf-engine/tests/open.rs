// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `Source::open` under the adapter's memory limit: a file no larger than the
//! limit is read once when it is opened, a larger one is read by offset as it
//! is used, and the engine answers the same from either.

use std::fs;
use std::path::{Path, PathBuf};

use kernkraft_fs::{Expect, FileStamp};
use kernkraft_pdf::doc::{Document, OpenOptions};
use kernkraft_pdf::file::ReadLimits;
use kernkraft_pdf_engine::edit::{ApplyRequest, Op};
use kernkraft_pdf_engine::open::Source;
use kernkraft_pdf_engine::read::TextRequest;
use kernkraft_pdf_engine::render::RenderRequest;
use kernkraft_pdf_engine::{Engine, Fields, PageRequest, WireError};

/// Options that read every file by offset; a test sets the limit it needs.
const OPTIONS: OpenOptions = OpenOptions {
    limits: ReadLimits {
        max_object_elements: 1 << 20,
        max_xref_entries: 1 << 24,
        max_object_stream_bytes: 1 << 26,
    },
    cached_objects: 64,
    cached_object_streams: 4,
    max_diagnostics: 100,
    memory_open_limit: 0,
};

/// A time to stamp the saves with: a PDF date.
const DATE: &str = "D:20261121103000Z";
const PAGE: u32 = 1;
const PICTURE_WIDTH_PX: u32 = 200;

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf")
}

/// A copy of the sample in a new folder, and its size.
fn copy_of_sample() -> (tempfile::TempDir, PathBuf, u64) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("work.pdf");
    fs::copy(sample(), &path).unwrap();
    let size = fs::metadata(&path).unwrap().len();
    (dir, path, size)
}

/// An engine that reads into memory the files up to `limit` bytes.
fn engine_with(limit: u64) -> Engine {
    Engine::new(OpenOptions {
        memory_open_limit: limit,
        ..OPTIONS
    })
}

fn open(engine: &Engine, path: &Path) -> i64 {
    let source = Source {
        path: path.to_path_buf(),
        password: String::new(),
    };
    engine.open(source).unwrap()["handle"].as_i64().unwrap()
}

fn truncate(path: &Path) {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(0)
        .unwrap();
}

fn text(engine: &Engine, handle: i64) -> Result<Fields, WireError> {
    engine.text(TextRequest {
        handle,
        page: PAGE,
        job: None,
    })
}

fn rotate(engine: &Engine, handle: i64) {
    engine
        .apply(ApplyRequest {
            handle,
            op: Op::Rotate {
                pages: vec![PAGE],
                degrees: 90,
            },
            job: None,
        })
        .unwrap();
}

fn rotation_of(path: &Path) -> u16 {
    Document::open(path, &OPTIONS, "")
        .unwrap()
        .page_geometry(PAGE)
        .unwrap()
        .rotate
}

/// A file of the limit's size is read into memory and one a byte larger is
/// not; text, a picture and a save are the same from either.
#[test]
fn a_file_under_the_limit_and_one_over_it_answer_the_same() {
    let (_dir, path, size) = copy_of_sample();
    let in_memory = engine_with(size);
    let by_offset = engine_with(size - 1);
    let memory_handle = open(&in_memory, &path);
    let offset_handle = open(&by_offset, &path);

    assert_eq!(
        text(&in_memory, memory_handle).unwrap(),
        text(&by_offset, offset_handle).unwrap()
    );
    let picture = |engine: &Engine, handle| {
        engine
            .render_picture(RenderRequest {
                handle,
                page: PAGE,
                region: None,
                width_px: PICTURE_WIDTH_PX,
                job: None,
            })
            .unwrap()
    };
    assert_eq!(
        picture(&in_memory, memory_handle),
        picture(&by_offset, offset_handle)
    );

    let original = fs::read(&path).unwrap();
    for (engine, handle, name) in [
        (&in_memory, memory_handle, "memory.pdf"),
        (&by_offset, offset_handle, "offset.pdf"),
    ] {
        rotate(engine, handle);
        let out = path.with_file_name(name);
        engine
            .save(handle, &out, Expect::Nothing, DATE, None)
            .unwrap();
        let written = fs::read(&out).unwrap();
        assert!(written.starts_with(&original), "{name}");
        assert_eq!(rotation_of(&out), 90, "{name}");
    }
}

/// The bytes of a file in memory were read when it was opened, so a file
/// emptied afterwards still reads.
#[test]
fn a_file_in_memory_reads_after_it_is_emptied() {
    let (_dir, path, size) = copy_of_sample();
    let engine = engine_with(size);
    let handle = open(&engine, &path);
    let before = text(&engine, handle).unwrap();
    truncate(&path);

    assert_eq!(text(&engine, handle).unwrap(), before);
    engine
        .page_info(PageRequest { handle, page: PAGE })
        .unwrap();
}

/// A file read by offset that is emptied afterwards is an error that names
/// what happened, and the engine goes on.
#[test]
fn a_file_by_offset_emptied_after_it_was_opened_is_an_error() {
    let (_dir, path, size) = copy_of_sample();
    let engine = engine_with(size - 1);
    let handle = open(&engine, &path);
    truncate(&path);

    let error = text(&engine, handle).unwrap_err();

    assert_eq!(error.kind, "ExternalModification");
    assert_eq!(error.path.as_deref(), Some(path.as_path()));
}

/// The save checks the file's stamp whichever way the file was read.
#[test]
fn a_file_changed_after_a_memory_open_is_not_replaced() {
    let (_dir, path, size) = copy_of_sample();
    let engine = engine_with(size);
    let handle = open(&engine, &path);
    rotate(&engine, handle);
    let stamp = FileStamp::of(&path).unwrap();
    let mut changed = fs::read(&path).unwrap();
    changed.push(b'\n');
    fs::write(&path, &changed).unwrap();

    let refused = engine
        .save(handle, &path, Expect::Unchanged(&stamp), DATE, None)
        .unwrap_err();

    assert_eq!(refused.kind, "ExternalModification");
    assert_eq!(fs::read(&path).unwrap(), changed);
}
