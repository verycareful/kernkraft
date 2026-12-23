// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The language a document states for its text: the catalog's `Lang`
//! (ISO 32000-1:2008, 14.9.2), a BCP 47 tag.

use crate::doc::{decode_text_string, Document};
use crate::syntax::Value;
use crate::PdfError;

const LANG_KEY: &[u8] = b"Lang";

/// The language the catalog's `Lang` states; `None` when there is none or it
/// is not a string.
pub(super) fn of_document(document: &Document) -> Result<Option<String>, PdfError> {
    let catalog = document.catalog()?;
    let Some(dictionary) = catalog.dictionary() else {
        return Ok(None);
    };
    Ok(match document.get(dictionary, LANG_KEY)?.value() {
        Value::String(string) => Some(decode_text_string(string.as_bytes()).text),
        _ => None,
    })
}
