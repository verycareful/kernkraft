// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Syntax errors in JSON, TOML, YAML and XML text, for the editors' error
//! marks: each a range of the text and a message, as the format's own
//! parser reports it.
//!
//! The ranges are UTF-8 byte offsets on character boundaries. An error the
//! parser places at one point is widened to the character there, so it can
//! be marked; at the end of the text it stays empty. Nothing is read from
//! disk or the network: an XML document's external entities are refused.
//! Checking never panics on any input.

mod json;
mod offsets;
mod toml;

/// A format [`check`] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// JSON (RFC 8259).
    Json,
    /// TOML 1.0.
    Toml,
}

/// A syntax error: the bytes `from..to` of the text and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// The first byte, on a character boundary.
    pub from: usize,
    /// The byte after the last, on a character boundary; `from <= to <=
    /// text.len()`.
    pub to: usize,
    /// The parser's message, without its position.
    pub message: String,
}

/// The syntax errors in `text` read as `format`, in text order; none when
/// it is valid. A parser stops at its first error, so there is at most one.
#[must_use]
pub fn check(format: Format, text: &str) -> Vec<Diagnostic> {
    let found = match format {
        Format::Json => json::check(text),
        Format::Toml => toml::check(text),
    };
    found
        .map(|(from, to, message)| offsets::diagnostic(text, from, to, message))
        .into_iter()
        .collect()
}
