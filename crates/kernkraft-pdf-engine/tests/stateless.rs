// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The form of the files the engine makes: a compacted copy has object
//! streams, and a merge, an extract and a split keep the cross-reference
//! table of their source.

use std::path::{Path, PathBuf};

use kernkraft_pdf::doc::{Document, OpenOptions};
use kernkraft_pdf::file::{ReadLimits, SectionForm};
use kernkraft_pdf_engine::open::Source;
use kernkraft_pdf_engine::save::CompactRequest;
use kernkraft_pdf_engine::stateless::{
    self, CompactFileRequest, ExtractRequest, MergeRequest, NewDocumentRequest, SplitRequest,
};
use kernkraft_pdf_engine::Engine;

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

/// A file with a cross-reference table.
fn source() -> Source {
    Source {
        path: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf"),
        password: String::new(),
    }
}

fn form(path: &Path) -> SectionForm {
    let document = Document::open(path, &OPTIONS, "").unwrap();
    assert_eq!(document.file().sections().len(), 1);
    document.file().sections()[0].form()
}

#[test]
fn both_compacted_copies_have_object_streams_and_are_smaller() {
    let engine = Engine::new(OPTIONS);
    let dir = tempfile::tempdir().unwrap();
    let by_path = dir.path().join("by-path.pdf");
    let by_handle = dir.path().join("by-handle.pdf");
    stateless::compact_file(
        &engine,
        CompactFileRequest {
            source: source(),
            out: by_path.clone(),
            job: None,
        },
    )
    .unwrap();
    let handle = engine.open(source()).unwrap()["handle"].as_i64().unwrap();
    engine
        .compact(CompactRequest {
            handle,
            out: by_handle.clone(),
            job: None,
        })
        .unwrap();
    let size = |path: &Path| std::fs::metadata(path).unwrap().len();
    for copy in [by_path, by_handle] {
        assert_eq!(form(&copy), SectionForm::Stream);
        assert!(size(&copy) < size(&source().path));
    }
}

#[test]
fn merge_extract_and_split_keep_the_table() {
    let engine = Engine::new(OPTIONS);
    assert_eq!(form(&source().path), SectionForm::Table);
    let dir = tempfile::tempdir().unwrap();
    let mut made: Vec<PathBuf> = stateless::merge_files(
        &engine,
        MergeRequest {
            sources: vec![source(), source()],
            out: dir.path().join("merged.pdf"),
            job: None,
        },
    )
    .unwrap();
    made.extend(
        stateless::extract_pages(
            &engine,
            ExtractRequest {
                source: source(),
                pages: vec![1],
                out: dir.path().join("extracted.pdf"),
                job: None,
            },
        )
        .unwrap(),
    );
    made.extend(
        stateless::split_by_ranges(
            &engine,
            SplitRequest {
                source: source(),
                ranges: "1,2".to_string(),
                out_dir: dir.path().to_path_buf(),
                job: None,
            },
        )
        .unwrap(),
    );
    assert_eq!(made.len(), 4);
    for path in made {
        assert_eq!(form(&path), SectionForm::Table, "{}", path.display());
    }
}

#[test]
fn a_new_document_is_written_once_and_never_over_a_file() {
    let engine = Engine::new(OPTIONS);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("new.pdf");
    let request = || NewDocumentRequest {
        width: 612.0,
        height: 792.0,
        pages: 2,
        out: out.clone(),
        job: None,
    };
    assert_eq!(stateless::new_file(&engine, request()).unwrap(), out);
    let made = Document::open(&out, &OPTIONS, "").unwrap();
    assert_eq!(made.page_count().unwrap(), 2);
    assert_eq!(
        stateless::new_file(&engine, request()).unwrap_err().kind,
        "Exists"
    );
}
