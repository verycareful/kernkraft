// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours and syntax errors for code files.
//!
//! [`Kernkraft::code_language`] names the language of a file. The webview
//! opens the file's text with [`Kernkraft::code_open`], passes on each change
//! with [`Kernkraft::code_edit`], and asks [`Kernkraft::code_highlight`] for
//! the colours of a range and [`Kernkraft::code_check`] for the syntax
//! errors. [`Kernkraft::code_close`] closes it; so does the end of its
//! window.
//!
//! Each call names the revision of the text it is about. One the document is
//! not at is refused with the kind `WrongRevision`, a change that does not
//! fit the text with `BadChange`, and a handle that is not open with
//! `UnknownHandle`; the webview then opens the text again. Commands may run
//! side by side, so the webview waits for the answer to an edit before it
//! asks about the new revision.
//!
//! One question works for a limited time and reads a text up to
//! [`kernkraft_code::MAX_CODE_UNITS`]. An answer whose `complete` is false
//! stopped short: what is missing from it was not read, so the webview must
//! not take an empty one for plain or valid text. Asking
//! again, or for a shorter range, may get to the end.
//!
//! Positions are UTF-16 code units, as JavaScript strings count them. Error
//! messages are left to the app: each error carries its kind and the symbol,
//! and the app words them in its own language.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kernkraft_code::{Change, Checked, CodeDocuments, CodeError, DocumentError, Highlights, Span};
use serde::{Deserialize, Serialize};
use tauri::Runtime;

use crate::error::{PluginError, WireError};
use crate::state::Kernkraft;

/// The language of a code file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireCodeLanguage {
    /// The stable id the other code commands take (`rust`, `cpp`).
    pub id: String,
    /// The name people know it by (`Rust`, `C++`).
    pub name: String,
    /// The format `syntax_check` takes for this file (`json`, `toml`,
    /// `yaml` or `xml`), or none when `code_check` is the check to use.
    pub syntax_format: Option<String>,
}

/// The open code documents, and the window each belongs to.
#[derive(Default)]
pub(crate) struct CodeState {
    documents: CodeDocuments,
    /// Handle to window label, for the documents opened from a window.
    owners: Mutex<HashMap<i64, String>>,
}

impl CodeState {
    fn owners(&self) -> MutexGuard<'_, HashMap<i64, String>> {
        self.owners.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An open code document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireCodeDocument {
    /// What the other calls name the document by. Never used again once it
    /// is closed.
    pub handle: i64,
    /// The revision of the text it was opened with.
    pub revision: u64,
}

/// UTF-16 code units `from..to` of the text replaced by `text`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireCodeChange {
    pub from: u32,
    pub to: u32,
    pub text: String,
}

/// A coloured span: UTF-16 code units `start..end` are `class`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSpan {
    pub start: u32,
    pub end: u32,
    /// One of kernkraft-code's fixed classes (`keyword`, `string`, ...).
    pub class: String,
}

/// A syntax error: UTF-16 code units `from..to`, empty where a symbol is missing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireCodeError {
    pub from: u32,
    pub to: u32,
    /// `missing` or `unexpected`.
    pub kind: String,
    /// The missing symbol's name, or the start of the unexpected text.
    pub symbol: String,
}

/// The colours of a range.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireHighlights {
    pub spans: Vec<WireSpan>,
    /// Whether all of the range was read.
    pub complete: bool,
}

/// The syntax errors of a text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireChecked {
    pub errors: Vec<WireCodeError>,
    /// Whether all of the text was read.
    pub complete: bool,
}

impl<R: Runtime> Kernkraft<R> {
    /// The language of the file named `path` (a path or a bare name; only
    /// the name is read), falling back to `mime`, or none.
    pub fn code_language(&self, path: String, mime: Option<String>) -> Option<WireCodeLanguage> {
        kernkraft_code::language_for(&path, mime.as_deref()).map(|language| WireCodeLanguage {
            id: language.id.to_owned(),
            name: language.name.to_owned(),
            syntax_format: kernkraft_code::syntax_format_of(language, &path).map(str::to_owned),
        })
    }

    /// Opens `text`, a file in the language `language` (a
    /// [`WireCodeLanguage::id`]). `origin` is the window the document belongs
    /// to: it is closed with the window.
    pub fn code_open(
        &self,
        language: String,
        text: String,
        origin: Option<String>,
    ) -> Result<WireCodeDocument, WireError> {
        let code = &self.0.code;
        let handle = code.documents.open(&language, text)?;
        if let Some(label) = origin {
            code.owners().insert(handle, label);
        }
        Ok(WireCodeDocument {
            handle,
            revision: 0,
        })
    }

    /// Makes `changes` to the text of `revision` and returns the new
    /// revision. The changes are in order, do not overlap, and all count in
    /// the text as it was before any of them.
    pub fn code_edit(
        &self,
        handle: i64,
        revision: u64,
        changes: Vec<WireCodeChange>,
    ) -> Result<u64, WireError> {
        let changes: Vec<Change> = changes.into_iter().map(Change::from).collect();
        Ok(self.0.code.documents.edit(handle, revision, &changes)?)
    }

    /// The coloured spans of the text of `revision` that touch UTF-16 code
    /// units `from..to`, each cut to that range, in order.
    pub fn code_highlight(
        &self,
        handle: i64,
        revision: u64,
        from: u32,
        to: u32,
    ) -> Result<WireHighlights, WireError> {
        let (from, to) = (from as usize, to as usize);
        let found = self
            .0
            .code
            .documents
            .highlight(handle, revision, from, to)?;
        Ok(WireHighlights::from(found))
    }

    /// The syntax errors of the text of `revision`, at most
    /// [`kernkraft_code::MAX_ERRORS`], in order. Empty for a language without
    /// a grammar to check against.
    pub fn code_check(&self, handle: i64, revision: u64) -> Result<WireChecked, WireError> {
        let found = self.0.code.documents.check(handle, revision)?;
        Ok(WireChecked::from(found))
    }

    /// Closes the document.
    pub fn code_close(&self, handle: i64) -> Result<(), WireError> {
        self.0.code.documents.close(handle)?;
        self.0.code.owners().remove(&handle);
        Ok(())
    }

    /// Closes the documents opened from window `label`, or every document
    /// opened from a window for `None`.
    pub(crate) fn code_shutdown(&self, label: Option<&str>) {
        let gone: Vec<i64> = self
            .0
            .code
            .owners()
            .extract_if(|_, owner| label.is_none_or(|label| owner == label))
            .map(|(handle, _)| handle)
            .collect();
        for handle in gone {
            // A handle the webview closed already is not an error here.
            let _ = self.0.code.documents.close(handle);
        }
    }
}

impl From<DocumentError> for WireError {
    fn from(error: DocumentError) -> WireError {
        if let DocumentError::UnknownLanguage(value) = error {
            return WireError::from(PluginError::InvalidArgument {
                what: "code language",
                value,
            });
        }
        WireError {
            kind: error.kind().to_owned(),
            message: error.to_string(),
            path: None,
            details: None,
        }
    }
}

impl From<WireCodeChange> for Change {
    fn from(change: WireCodeChange) -> Change {
        Change {
            from: change.from as usize,
            to: change.to as usize,
            text: change.text,
        }
    }
}

fn units(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl From<Highlights> for WireHighlights {
    fn from(found: Highlights) -> WireHighlights {
        WireHighlights {
            spans: found.spans.into_iter().map(WireSpan::from).collect(),
            complete: found.complete,
        }
    }
}

impl From<Checked> for WireChecked {
    fn from(found: Checked) -> WireChecked {
        WireChecked {
            errors: found.errors.into_iter().map(WireCodeError::from).collect(),
            complete: found.complete,
        }
    }
}

impl From<Span> for WireSpan {
    fn from(s: Span) -> WireSpan {
        WireSpan {
            start: units(s.start),
            end: units(s.end),
            class: s.class.as_str().to_owned(),
        }
    }
}

impl From<CodeError> for WireCodeError {
    fn from(e: CodeError) -> WireCodeError {
        WireCodeError {
            from: units(e.from),
            to: units(e.to),
            kind: e.kind.as_str().to_owned(),
            symbol: e.symbol,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use tauri::test::{mock_app, MockRuntime};

    use super::*;

    fn open_from(kk: &Kernkraft<MockRuntime>, window: &str) -> i64 {
        let (language, text) = ("python".to_owned(), "x = 1\n".to_owned());
        let opened = kk.code_open(language, text, Some(window.to_owned()));
        opened.unwrap().handle
    }

    #[test]
    fn closing_a_window_closes_its_documents_and_no_others() {
        let app = mock_app();
        let kk = Kernkraft::new(app.handle().clone(), crate::Config::default());
        let (gone, kept) = (open_from(&kk, "one"), open_from(&kk, "two"));

        kk.shutdown(Some("one"));

        assert_eq!(kk.code_check(gone, 0).unwrap_err().kind, "UnknownHandle");
        let change = WireCodeChange {
            from: 4,
            to: 5,
            text: "2".to_owned(),
        };
        assert_eq!(kk.code_edit(kept, 0, vec![change]).unwrap(), 1);
        let spans = kk.code_highlight(kept, 1, 0, 6).unwrap().spans;
        assert!(spans.iter().any(|s| s.class == "number"), "{spans:?}");
        kk.shutdown(None);
        assert_eq!(kk.code_check(kept, 1).unwrap_err().kind, "UnknownHandle");
        assert!(kk.0.code.owners().is_empty());
    }
}
