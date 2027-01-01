// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! XML 1.0, read by roxmltree. It reads no file and no address: an
//! external entity is an error, never a fetch. Internal entities are
//! expanded within a limit counted beforehand (see `entities`), and within
//! roxmltree's own limits on depth and count.

use roxmltree::{Document, ParsingOptions};

use crate::entities::{past_limit, MAX_ADDED};
use crate::offsets::line_char_column;

/// The deepest elements may nest. roxmltree recurses once per level, so a
/// few kilobytes of opening tags would otherwise overflow a thread's stack
/// and end the process: a debug build used about 2 KB a level, and Android's
/// worker threads have about 1 MB. Real documents rarely pass a few dozen.
pub const DEPTH_LIMIT: usize = 256;

/// The first error in `text`: its byte range and message.
pub(crate) fn check(text: &str) -> Option<(usize, usize, String)> {
    if let Some(at) = too_deep(text, DEPTH_LIMIT) {
        return Some((
            at,
            at,
            format!("elements nested more than {DEPTH_LIMIT} deep"),
        ));
    }
    if let Some(at) = past_limit(text) {
        return Some((
            at,
            at,
            format!("entities expand to over {MAX_ADDED} bytes more than the text itself"),
        ));
    }
    let options = ParsingOptions {
        allow_dtd: true,
        // A node takes at least a byte of the text or of what entities add
        // to it, at most `past_limit`'s limit.
        nodes_limit: u32::try_from(text.len().saturating_mul(2).saturating_add(MAX_ADDED))
            .unwrap_or(u32::MAX),
        // No external entity is ever resolved.
        entity_resolver: None,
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

/// The byte offset of the first opening tag deeper than `limit`, in one
/// pass. Any reader built on roxmltree asks this first (see [`DEPTH_LIMIT`]). Comments, CDATA sections, processing instructions and the
/// document type declaration hold no tags, and a quoted attribute value may
/// hold `>`. Malformed markup is left to roxmltree to report.
pub fn too_deep(text: &str, limit: usize) -> Option<usize> {
    let b = text.as_bytes();
    let find = |from: usize, pat: &str| {
        text[from..]
            .find(pat)
            .map_or(b.len(), |at| from + at + pat.len())
    };
    let mut depth = 0usize;
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &text[i..];
        if rest.starts_with("<!--") {
            i = find(i + 4, "-->");
        } else if rest.starts_with("<![CDATA[") {
            i = find(i + 9, "]]>");
        } else if rest.starts_with("<?") {
            i = find(i + 2, "?>");
        } else if rest.starts_with("<!") {
            i = declaration_end(b, i + 2);
        } else if rest.starts_with("</") {
            depth = depth.saturating_sub(1);
            i = find(i + 2, ">");
        } else {
            let (end, empty) = tag_end(b, i + 1);
            if !empty {
                depth += 1;
                if depth > limit {
                    return Some(i);
                }
            }
            i = end;
        }
    }
    None
}

/// The index after a start tag that begins at `from` (after its `<`), and
/// whether it ends in `/>`.
fn tag_end(b: &[u8], mut from: usize) -> (usize, bool) {
    let mut quote = None;
    while from < b.len() {
        match (quote, b[from]) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, c @ (b'"' | b'\'')) => quote = Some(c),
            (None, b'>') => return (from + 1, from > 0 && b[from - 1] == b'/'),
            _ => {}
        }
        from += 1;
    }
    (b.len(), false)
}

/// The index after a `<!...>` declaration that begins at `from` (after its
/// `<!`), with an internal subset in brackets and quoted strings skipped.
fn declaration_end(b: &[u8], mut from: usize) -> usize {
    let mut quote = None;
    let mut brackets = 0usize;
    while from < b.len() {
        match (quote, b[from]) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, c @ (b'"' | b'\'')) => quote = Some(c),
            (None, b'[') => brackets += 1,
            (None, b']') => brackets = brackets.saturating_sub(1),
            (None, b'>') if brackets == 0 => return from + 1,
            _ => {}
        }
        from += 1;
    }
    b.len()
}
