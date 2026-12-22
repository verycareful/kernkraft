// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours and syntax errors for code files in Kern Android's text editor,
//! as request strings (see `kernkraft_code`):
//!
//! - [`language`]: `{"path": "...", "mime": "..." | null}` answers
//!   `{"ok":true,"language":{"id","name","syntax_format"} | null}`, where
//!   `syntax_format` names the format [`crate::syntax::check`] takes for the
//!   file, or is null when [`check`] is the one to use.
//! - [`highlight`]: `{"language": id, "text": "...", "from": n, "to": n}`
//!   answers `{"ok":true,"spans":[{"start","end","class"}]}`.
//! - [`check`]: `{"language": id, "text": "..."}` answers
//!   `{"ok":true,"errors":[{"from","to","kind","symbol"}]}`, where `kind`
//!   is `missing` or `unexpected` and the app words the message.
//!
//! Positions count UTF-16 code units, as a Kotlin string does. An unknown
//! language id is a `BadRequest`. Kern Desktop gets the same answers through
//! kernkraft-tauri.

use kernkraft_code::Language;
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
struct HighlightRequest {
    language: String,
    text: String,
    from: usize,
    to: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckRequest {
    language: String,
    text: String,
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

/// The coloured spans of the request's text in its range.
pub fn highlight(request: &str) -> String {
    run(request, |r: HighlightRequest| {
        let language = known(&r.language)?;
        let spans: Vec<Value> = kernkraft_code::highlight(language.id, &r.text, r.from, r.to)
            .into_iter()
            .map(|s| json!({ "start": s.start, "end": s.end, "class": s.class.as_str() }))
            .collect();
        let mut fields = Fields::new();
        fields.insert("spans".to_owned(), Value::Array(spans));
        Ok(fields)
    })
}

/// The syntax errors of the request's text.
pub fn check(request: &str) -> String {
    run(request, |r: CheckRequest| {
        let language = known(&r.language)?;
        let errors: Vec<Value> = kernkraft_code::check(language.id, &r.text)
            .into_iter()
            .map(|e| {
                json!({ "from": e.from, "to": e.to, "kind": e.kind.as_str(), "symbol": e.symbol })
            })
            .collect();
        let mut fields = Fields::new();
        fields.insert("errors".to_owned(), Value::Array(errors));
        Ok(fields)
    })
}

fn known(id: &str) -> Result<&'static Language, WireError> {
    kernkraft_code::language_by_id(id)
        .ok_or_else(|| WireError::bad_request(format!("not a code language: {id}")))
}
