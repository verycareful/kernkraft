// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! What `render` answers beyond the picture: the text it left out. The
//! answer is `width`, `height`, `bytes` and `left_out`, a list made for this
//! render alone, so a second render of the same page lists the same again.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use kernkraft_pdf::doc::OpenOptions;
use kernkraft_pdf::file::ReadLimits;
use kernkraft_pdf_engine::open::Source;
use kernkraft_pdf_engine::render::RenderRequest;
use kernkraft_pdf_engine::Engine;
use serde_json::{json, Value};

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

/// Text in `F1`.
const HELLO: &str = "BT /F1 24 Tf 10 40 Td (Hello) Tj ET";

/// The width of the picture the tests ask for, in pixels.
const WIDTH_PX: u32 = 100;

/// A one-page file, 200 by 100 points, that draws `content`, which may use
/// `F1`, the standard font Helvetica, which the file does not embed. The
/// engine is given no font list, so no face exists for it. Object offsets are
/// counted as the file is written.
fn file_drawing(content: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let mut file = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(file.len());
        write!(file, "{} 0 obj\n{body}\nendobj\n", index + 1).unwrap();
    }
    let xref = file.len();
    write!(file, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).unwrap();
    for offset in offsets {
        writeln!(file, "{offset:010} 00000 n ").unwrap();
    }
    write!(
        file,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    )
    .unwrap();
    file.into_bytes()
}

fn open_file(engine: &Engine, path: PathBuf) -> i64 {
    let source = Source {
        path,
        password: String::new(),
    };
    engine.open(source).unwrap()["handle"].as_i64().unwrap()
}

fn render(engine: &Engine, handle: i64) -> serde_json::Map<String, Value> {
    let request = || RenderRequest {
        handle,
        page: 1,
        region: None,
        width_px: WIDTH_PX,
        job: None,
    };
    let bytes = engine.render_size(request()).unwrap()["bytes"]
        .as_u64()
        .unwrap();
    let mut buffer = vec![0_u8; usize::try_from(bytes).unwrap()];
    engine.render(request(), &mut buffer).unwrap()
}

#[test]
fn a_render_lists_the_font_it_could_not_draw() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unembedded.pdf");
    std::fs::write(&path, file_drawing(HELLO)).unwrap();
    let engine = Engine::new(OPTIONS);
    let handle = open_file(&engine, path);

    let answer = render(&engine, handle);

    assert_eq!(
        answer["left_out"],
        json!([{ "kind": "font_unavailable", "resource": "F1", "base_font": "Helvetica" }])
    );
}

#[test]
fn every_render_of_a_page_lists_what_it_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unembedded.pdf");
    std::fs::write(&path, file_drawing(HELLO)).unwrap();
    let engine = Engine::new(OPTIONS);
    let handle = open_file(&engine, path);

    let first = render(&engine, handle);
    let second = render(&engine, handle);

    assert_eq!(second["left_out"], first["left_out"]);
    assert_eq!(first["left_out"].as_array().unwrap().len(), 1);
}

#[test]
fn a_page_with_no_text_has_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shapes.pdf");
    std::fs::write(&path, file_drawing("0 0 100 50 re f")).unwrap();
    let engine = Engine::new(OPTIONS);
    let handle = open_file(&engine, path);

    let answer = render(&engine, handle);

    assert_eq!(answer["left_out"], json!([]));
}

#[test]
fn each_font_a_page_cannot_draw_is_listed() {
    // testdata/kern-sample.pdf shows its text in Helvetica-Bold (`/F1`) and
    // Helvetica (`/F2`), neither embedded, and the engine has no font list.
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf");
    let engine = Engine::new(OPTIONS);
    let handle = open_file(&engine, sample);

    let answer = render(&engine, handle);

    assert_eq!(
        answer["left_out"],
        json!([
            { "kind": "font_unavailable", "resource": "F1", "base_font": "Helvetica-Bold" },
            { "kind": "font_unavailable", "resource": "F2", "base_font": "Helvetica" },
        ])
    );
}

#[test]
fn the_size_answer_has_no_list() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf");
    let engine = Engine::new(OPTIONS);
    let handle = open_file(&engine, sample);

    let size = engine
        .render_size(RenderRequest {
            handle,
            page: 1,
            region: None,
            width_px: WIDTH_PX,
            job: None,
        })
        .unwrap();

    assert!(!size.contains_key("left_out"));
}

#[test]
fn render_picture_answers_what_render_writes_into_a_buffer() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf");
    let engine = Engine::new(OPTIONS);
    let handle = open_file(&engine, sample);
    let request = || RenderRequest {
        handle,
        page: 1,
        region: Some([0.25, 0.1, 0.75, 0.6]),
        width_px: WIDTH_PX,
        job: None,
    };
    let bytes = engine.render_size(request()).unwrap()["bytes"]
        .as_u64()
        .unwrap();
    let mut buffer = vec![0_u8; usize::try_from(bytes).unwrap()];
    let written = engine.render(request(), &mut buffer).unwrap();

    let (answer, picture) = engine.render_picture(request()).unwrap();

    assert_eq!(answer, written);
    assert_eq!(picture, buffer);
}

#[test]
fn render_picture_checks_the_request_as_render_does() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf");
    let engine = Engine::new(OPTIONS);
    let handle = open_file(&engine, sample);

    let refused = engine
        .render_picture(RenderRequest {
            handle,
            page: 1,
            region: None,
            width_px: 0,
            job: None,
        })
        .unwrap_err();

    assert_eq!(refused.kind, "BadRequest");
}
