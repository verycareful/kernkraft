// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours and syntax errors for code files in Kern Android's text editor,
//! as request strings (see `kernkraft_code`):
//!
//! - [`language`]: `{"path": "...", "mime": "..." | null}` answers
//!   `{"ok":true,"language":{"id","name","syntax_format"} | null}`, where
//!   `syntax_format` names the format [`crate::syntax::check`] takes for the
//!   file, or is null when [`check`] is the one to use.
//! - [`open`]: `{"language": id, "text": "..."}` answers
//!   `{"ok":true,"handle":n,"revision":0}`. The document stays open until
//!   [`close`].
//! - [`edit`]: `{"handle": n, "revision": n, "changes": [{"from","to","text"}]}`
//!   replaces units `from..to` of the text of `revision` and answers
//!   `{"ok":true,"revision":n}`, the new one. The changes are in order, do
//!   not overlap, and all count in the text as it was before any of them.
//! - [`highlight`]: `{"handle": n, "revision": n, "from": n, "to": n}`
//!   answers `{"ok":true,"spans":[{"start","end","class"}],"complete":b}`.
//! - [`check`]: `{"handle": n, "revision": n}` answers
//!   `{"ok":true,"errors":[{"from","to","kind","symbol"}],"complete":b}`,
//!   where `kind` is `missing` or `unexpected` and the app words the message.
//! - [`close`]: `{"handle": n}` answers `{"ok":true}`.
//!
//! One question works for a limited time and reads a text up to
//! [`kernkraft_code::MAX_CODE_UNITS`]. An answer whose `complete` is false
//! stopped short: what is missing from it was not read, so the app must not
//! take an empty one for plain or valid text. Asking again, or
//! for a shorter range, may get to the end.
//!
//! Positions count UTF-16 code units, as a Kotlin string does. An unknown
//! language id is a `BadRequest`. A revision the document is not at is a
//! `WrongRevision`, a change that does not fit the text a `BadChange` and a
//! handle that is not open an `UnknownHandle`; the app then opens the text
//! again. Kern Desktop gets the same answers through kernkraft-tauri.

use std::sync::OnceLock;

use kernkraft_code::{Change, CodeDocuments, DocumentError};
use kernkraft_pdf_engine::{Fields, WireError};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::guard::run;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageRequest {
    path: String,
    #[serde(default)]
    mime: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenRequest {
    language: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditRequest {
    handle: i64,
    revision: u64,
    changes: Vec<ChangeRequest>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeRequest {
    from: usize,
    to: usize,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HighlightRequest {
    handle: i64,
    revision: u64,
    from: usize,
    to: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckRequest {
    handle: i64,
    revision: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseRequest {
    handle: i64,
}

/// The documents the app has open.
fn documents() -> &'static CodeDocuments {
    static DOCUMENTS: OnceLock<CodeDocuments> = OnceLock::new();
    DOCUMENTS.get_or_init(CodeDocuments::default)
}

/// The language of the file the request names.
pub fn language(request: &str) -> String {
    run(request, |r: LanguageRequest| {
        let found = kernkraft_code::language_for(&r.path, r.mime.as_deref()).map(|l| {
            json!({
                "id": l.id,
                "name": l.name,
                "syntax_format": kernkraft_code::syntax_format_of(l, &r.path),
            })
        });
        let mut fields = Fields::new();
        fields.insert("language".to_owned(), found.unwrap_or(Value::Null));
        Ok(fields)
    })
}

/// Opens the request's text.
pub fn open(request: &str) -> String {
    run(request, |r: OpenRequest| {
        let handle = documents().open(&r.language, r.text).map_err(refused)?;
        Ok(fields([("handle", json!(handle)), ("revision", json!(0))]))
    })
}

/// Makes the request's changes to its document.
pub fn edit(request: &str) -> String {
    run(request, |r: EditRequest| {
        let changes: Vec<Change> = r
            .changes
            .into_iter()
            .map(|c| Change {
                from: c.from,
                to: c.to,
                text: c.text,
            })
            .collect();
        let revision = documents()
            .edit(r.handle, r.revision, &changes)
            .map_err(refused)?;
        Ok(fields([("revision", json!(revision))]))
    })
}

/// The coloured spans of the request's document in its range.
pub fn highlight(request: &str) -> String {
    run(request, |r: HighlightRequest| {
        let found = documents()
            .highlight(r.handle, r.revision, r.from, r.to)
            .map_err(refused)?;
        let spans: Vec<Value> = found
            .spans
            .into_iter()
            .map(|s| json!({ "start": s.start, "end": s.end, "class": s.class.as_str() }))
            .collect();
        Ok(fields([
            ("spans", Value::Array(spans)),
            ("complete", json!(found.complete)),
        ]))
    })
}

/// The syntax errors of the request's document.
pub fn check(request: &str) -> String {
    run(request, |r: CheckRequest| {
        let found = documents().check(r.handle, r.revision).map_err(refused)?;
        let errors: Vec<Value> = found
            .errors
            .into_iter()
            .map(|e| {
                json!({ "from": e.from, "to": e.to, "kind": e.kind.as_str(), "symbol": e.symbol })
            })
            .collect();
        Ok(fields([
            ("errors", Value::Array(errors)),
            ("complete", json!(found.complete)),
        ]))
    })
}

/// Closes the request's document.
pub fn close(request: &str) -> String {
    run(request, |r: CloseRequest| {
        documents().close(r.handle).map_err(refused)?;
        Ok(Fields::new())
    })
}

fn fields<const N: usize>(named: [(&str, Value); N]) -> Fields {
    named
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

fn refused(error: DocumentError) -> WireError {
    match error {
        DocumentError::UnknownLanguage(_) => WireError::bad_request(error.to_string()),
        _ => WireError::new(error.kind(), error.to_string()),
    }
}
