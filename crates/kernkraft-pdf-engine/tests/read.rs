// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `Engine::open` of a document that can be read but not edited in place: it
//! is held for reading only. Its reads answer as those of the same objects
//! reached through a sound cross-reference; every step, undo, redo and save
//! answers the refusal the open named, and `compact` writes a copy that
//! opens for editing.

use std::fs;
use std::path::{Path, PathBuf};

use kernkraft_fs::Expect;
use kernkraft_pdf::doc::{Document, OpenOptions};
use kernkraft_pdf::file::ReadLimits;
use kernkraft_pdf::PdfError;
use kernkraft_pdf_engine::edit::{ApplyRequest, Op};
use kernkraft_pdf_engine::open::Source;
use kernkraft_pdf_engine::read::{SearchRequest, TextRequest};
use kernkraft_pdf_engine::render::RenderRequest;
use kernkraft_pdf_engine::save::{AppendRequest, CompactRequest, ConfirmRequest};
use kernkraft_pdf_engine::{
    Engine, Fields, HandleRequest, NotEditable, PageRequest, Session, WireError,
};
use serde_json::Value;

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
const DATE: &str = "D:20261212103000Z";

/// The width the pages are drawn at: small, the comparison is of every byte.
const WIDTH_PX: u32 = 120;

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf")
}

/// The sample with its last `startxref` pointing past the end of the file,
/// so its cross-reference has to be rebuilt: the same objects, reached by
/// another way.
fn rebuilt_copy(dir: &Path) -> PathBuf {
    const MARKER: &[u8] = b"startxref\n";
    const PAST_THE_END: &[u8] = b"7777777\n%%EOF\n";
    let mut bytes = fs::read(sample()).unwrap();
    let at = bytes
        .windows(MARKER.len())
        .rposition(|window| window == MARKER)
        .unwrap();
    bytes.truncate(at + MARKER.len());
    bytes.extend_from_slice(PAST_THE_END);
    let path = dir.join("rebuilt.pdf");
    fs::write(&path, bytes).unwrap();
    path
}

fn opened(engine: &Engine, path: &Path) -> Fields {
    engine
        .open(Source {
            path: path.to_path_buf(),
            password: String::new(),
        })
        .unwrap()
}

fn handle_of(fields: &Fields) -> i64 {
    fields["handle"].as_i64().unwrap()
}

fn rotate(handle: i64) -> ApplyRequest {
    ApplyRequest {
        handle,
        op: Op::Rotate {
            pages: vec![1],
            degrees: 90,
        },
        job: None,
    }
}

fn render(engine: &Engine, handle: i64) -> Vec<u8> {
    let request = || RenderRequest {
        handle,
        page: 1,
        region: None,
        width_px: WIDTH_PX,
        job: None,
    };
    let size = engine.render_size(request()).unwrap();
    let mut buffer = vec![0; usize::try_from(size["bytes"].as_u64().unwrap()).unwrap()];
    engine.render(request(), &mut buffer).unwrap();
    buffer
}

fn text(engine: &Engine, handle: i64) -> Fields {
    engine
        .text(TextRequest {
            handle,
            page: 1,
            job: None,
        })
        .unwrap()
}

/// The first word of the page's first line, to search for.
fn first_word(text: &Fields) -> String {
    text["lines"][0]["text"]
        .as_str()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned()
}

fn search(engine: &Engine, handle: i64, query: &str) -> Value {
    engine
        .search(SearchRequest {
            handle,
            page: 1,
            query: query.to_owned(),
            case_sensitive: true,
            whole_word: false,
            job: None,
        })
        .unwrap()["matches"]
        .clone()
}

fn assert_refused(result: Result<impl std::fmt::Debug, WireError>) {
    assert_eq!(result.unwrap_err().kind, "RebuiltNotEditable");
}

#[test]
fn a_sound_file_opens_for_editing() {
    let engine = Engine::new(OPTIONS);
    let fields = opened(&engine, &sample());
    assert_eq!(fields["editable"], true);
    assert!(!fields.contains_key("not_editable"));
}

#[test]
fn a_file_whose_cross_reference_was_rebuilt_opens_for_reading_only() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(OPTIONS);
    let fields = opened(&engine, &rebuilt_copy(dir.path()));
    assert_eq!(fields["editable"], false);
    assert_eq!(fields["not_editable"], "RebuiltNotEditable");
    assert_eq!(fields["revision"], 0);
}

#[test]
fn its_pages_read_draw_and_search_as_the_sound_files_do() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(OPTIONS);
    let sound = handle_of(&opened(&engine, &sample()));
    let rebuilt = handle_of(&opened(&engine, &rebuilt_copy(dir.path())));

    let page = |handle| engine.page_info(PageRequest { handle, page: 1 }).unwrap();
    assert_eq!(page(rebuilt), page(sound));
    assert_eq!(render(&engine, rebuilt), render(&engine, sound));

    let sound_text = text(&engine, sound);
    let rebuilt_text = text(&engine, rebuilt);
    assert_eq!(rebuilt_text["lines"], sound_text["lines"]);
    let word = first_word(&sound_text);
    let found = search(&engine, rebuilt, &word);
    assert!(!found.as_array().unwrap().is_empty());
    assert_eq!(found, search(&engine, sound, &word));
}

#[test]
fn every_block_of_it_is_not_editable_for_the_documents_reason() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(OPTIONS);
    let handle = handle_of(&opened(&engine, &rebuilt_copy(dir.path())));
    let blocks = text(&engine, handle)["blocks"].as_array().unwrap().clone();
    assert!(!blocks.is_empty());
    for block in blocks {
        assert_eq!(block["editable"], false);
        assert_eq!(block["reason"], "RebuiltNotEditable");
    }
}

#[test]
fn a_step_an_undo_a_redo_and_every_save_answer_the_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(OPTIONS);
    let path = rebuilt_copy(dir.path());
    let before = fs::read(&path).unwrap();
    let handle = handle_of(&opened(&engine, &path));

    assert_refused(engine.apply(rotate(handle)));
    assert_refused(engine.undo(HandleRequest { handle }));
    assert_refused(engine.redo(HandleRequest { handle }));
    let saved = dir.path().join("saved.pdf");
    assert_refused(engine.save(handle, &saved, Expect::Nothing, DATE, None));
    let appended = dir.path().join("appended.bin");
    assert_refused(engine.append_since(AppendRequest {
        handle,
        base_length: u64::try_from(before.len()).unwrap(),
        out: appended.clone(),
        modified: DATE.to_owned(),
        job: None,
    }));
    assert_refused(engine.confirm_appended(ConfirmRequest {
        handle,
        length: u64::try_from(before.len()).unwrap(),
    }));

    assert!(!saved.exists());
    assert!(!appended.exists());
    assert_eq!(fs::read(&path).unwrap(), before);
    // The refusals took no step: the reads still answer at revision 0.
    assert_eq!(text(&engine, handle)["revision"], 0);
}

#[test]
fn its_compacted_copy_opens_for_editing() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(OPTIONS);
    let path = rebuilt_copy(dir.path());
    let before = fs::read(&path).unwrap();
    let handle = handle_of(&opened(&engine, &path));
    let out = dir.path().join("compacted.pdf");

    engine
        .compact(CompactRequest {
            handle,
            out: out.clone(),
            job: None,
        })
        .unwrap();

    assert_eq!(fs::read(&path).unwrap(), before);
    let copy = opened(&engine, &out);
    assert_eq!(copy["editable"], true);
    let copy = handle_of(&copy);
    assert_eq!(render(&engine, copy), render(&engine, handle));
    engine.apply(rotate(copy)).unwrap();
}

#[test]
fn an_earlier_revision_is_held_for_reading_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two-revisions.pdf");
    let engine = Engine::new(OPTIONS);
    let handle = handle_of(&opened(&engine, &sample()));
    engine.apply(rotate(handle)).unwrap();
    engine
        .save(handle, &path, Expect::Nothing, DATE, None)
        .unwrap();

    let newest = Document::open(&path, &OPTIONS, "").unwrap();
    assert!(newest.revisions().unwrap().len() >= 2);
    let earlier = Session::open(newest.open_revision(0).unwrap()).unwrap();
    assert_eq!(earlier.not_editable(), Some(NotEditable::Revision));
    assert!(matches!(earlier.edit(), Err(PdfError::RevisionNotEditable)));
    assert_eq!(
        earlier.document().page_count().unwrap(),
        newest.page_count().unwrap()
    );
    assert_eq!(Session::open(newest).unwrap().not_editable(), None);
}
