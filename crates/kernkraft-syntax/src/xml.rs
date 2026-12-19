// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! XML 1.0, read by roxmltree. It reads no file and no address: an
//! external entity is an error, never a fetch. Internal entities are
//! expanded with roxmltree's own limits on depth and count, and the tree is
//! capped, so an entity that expands without end is an error too.

use roxmltree::{Document, ParsingOptions};

use crate::offsets::line_char_column;

/// The most nodes a checked document may expand to.
const NODES_LIMIT: u32 = 10_000_000;

/// The first error in `text`: its byte range and message.
pub(crate) fn check(text: &str) -> Option<(usize, usize, String)> {
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: NODES_LIMIT,
    };
    let err = Document::parse_with_options(text, options).err()?;
    // roxmltree counts rows by line feeds and columns in characters.
    let pos = err.pos();
    let at = line_char_column(text, pos.row as usize, pos.col as usize);
    Some((at, at, message(&err)))
}

/// The error's text without roxmltree's " at R:C".
fn message(err: &roxmltree::Error) -> String {
    let full = err.to_string();
    match full.rfind(" at ") {
        Some(at)
            if full[at + 4..]
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b':') =>
        {
            full[..at].to_owned()
        }
        _ => full,
    }
}
