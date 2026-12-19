// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Markdown for Kern Android's preview, as a request string:
//! `{"source": "...", "baseDir": "/abs/dir" | null}` answers
//! `{"ok":true,"body","hasMath","hasCode","hasMermaid","problems":[{"lines":[a,b],"kind","message"}]}`
//! (see `kernkraft_markdown::render`), or the failure of [`guard`](crate::guard).
//! `baseDir` is the folder the document is in, for its relative images
//! and links; null, or left out, when the document has none (a file shared
//! from another app). Problem kinds are `image_missing`,
//! `image_too_large`, `image_type`, `image_remote`, `link_missing_file`,
//! `link_missing_heading` and `front_matter`, as Kern Desktop gets them.

use std::path::PathBuf;

use kernkraft_markdown::{Limits, MarkdownError, ProblemKind};
use kernkraft_pdf_engine::{Fields, WireError};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::guard::run;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RenderRequest {
    source: String,
    #[serde(default)]
    base_dir: Option<PathBuf>,
}

/// Renders the request's `source` against its `baseDir`.
pub fn render(request: &str) -> String {
    run(request, |r: RenderRequest| {
        if let Some(dir) = &r.base_dir {
            if !dir.is_absolute() {
                return Err(WireError::bad_request(format!(
                    "baseDir is not absolute: {}",
                    dir.display()
                )));
            }
        }
        let rendered =
            kernkraft_markdown::render(&r.source, r.base_dir.as_deref(), &Limits::default())
                .map_err(|e| failure(&e))?;
        let problems: Vec<Value> = rendered
            .problems
            .into_iter()
            .map(|p| {
                json!({
                    "lines": [p.lines.0, p.lines.1],
                    "kind": kind_name(p.kind),
                    "message": p.message,
                })
            })
            .collect();
        let mut fields = Fields::new();
        fields.insert("body".to_owned(), Value::String(rendered.body));
        fields.insert("hasMath".to_owned(), Value::Bool(rendered.has_math));
        fields.insert("hasCode".to_owned(), Value::Bool(rendered.has_code));
        fields.insert("hasMermaid".to_owned(), Value::Bool(rendered.has_mermaid));
        fields.insert("problems".to_owned(), Value::Array(problems));
        Ok(fields)
    })
}

fn failure(e: &MarkdownError) -> WireError {
    match e {
        MarkdownError::Io { path, .. } => {
            let mut error = WireError::new("Io", e.to_string());
            error.path = Some(path.clone());
            error
        }
        _ => WireError::new("Internal", e.to_string()),
    }
}

fn kind_name(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::ImageMissing => "image_missing",
        ProblemKind::ImageTooLarge => "image_too_large",
        ProblemKind::ImageType => "image_type",
        ProblemKind::ImageRemote => "image_remote",
        ProblemKind::LinkMissingFile => "link_missing_file",
        ProblemKind::LinkMissingHeading => "link_missing_heading",
        ProblemKind::FrontMatter => "front_matter",
        _ => "other",
    }
}
