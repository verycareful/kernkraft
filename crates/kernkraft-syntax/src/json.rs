// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! JSON (RFC 8259), read by serde_json without building a value.

use crate::offsets::line_column;

/// The first error in `text`: its byte range and message.
pub(crate) fn check(text: &str) -> Option<(usize, usize, String)> {
    let err = serde_json::from_str::<serde::de::IgnoredAny>(text).err()?;
    // serde_json counts columns in bytes, from 1.
    let at = line_column(text, err.line(), err.column());
    Some((at, at, message(&err)))
}

/// The error's text without serde_json's " at line L column C".
fn message(err: &serde_json::Error) -> String {
    let full = err.to_string();
    match full.rfind(" at line ") {
        Some(at) => full[..at].to_owned(),
        None => full,
    }
}
