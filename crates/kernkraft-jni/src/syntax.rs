// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Syntax errors for Kern Android's text editor, as a request string:
//! `{"format": "json" | "toml" | "yaml" | "xml", "text": "..."}` answers
//! `{"ok":true,"diagnostics":[{"from","to","message"}]}` (see
//! `kernkraft_syntax::check`), or the failure of [`guard`](crate::guard).
//! `from` and `to` count UTF-16 code units, as a Kotlin string does, so the
//! editor marks them as they are; no diagnostic means the text is valid.
//! Kern Desktop gets the same errors through kernkraft-tauri.

use kernkraft_pdf_engine::{Fields, WireError};
use kernkraft_syntax::Format;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::guard::run;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckRequest {
    format: String,
    text: String,
}

/// Checks the request's `text` as its `format`.
pub fn check(request: &str) -> String {
    run(request, |r: CheckRequest| {
        let format = match r.format.as_str() {
            "json" => Format::Json,
            "toml" => Format::Toml,
            "yaml" => Format::Yaml,
            "xml" => Format::Xml,
            other => {
                return Err(WireError::bad_request(format!(
                    "format is not json, toml, yaml or xml: {other}"
                )))
            }
        };
        let found = kernkraft_syntax::check(format, &r.text);
        let bytes: Vec<usize> = found.iter().flat_map(|d| [d.from, d.to]).collect();
        let units = kernkraft_syntax::utf16_offsets(&r.text, &bytes);
        let diagnostics: Vec<Value> = found
            .into_iter()
            .zip(units.as_chunks::<2>().0)
            .map(|(d, [from, to])| json!({ "from": from, "to": to, "message": d.message }))
            .collect();
        let mut fields = Fields::new();
        fields.insert("diagnostics".to_owned(), Value::Array(diagnostics));
        Ok(fields)
    })
}
