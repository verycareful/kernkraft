// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Markdown with everything that is not prose blanked out, byte for byte, so
//! that a place in the result is the same place in the source.

use std::ops::Range;

use kernkraft_markdown::{source_spans, Span, SpanKind};

/// The bytes of a span that are not prose: all of code and the like, and the
/// destination of a link or image.
fn hidden(text: &str, span: &Span) -> Option<Range<usize>> {
    match span.kind {
        SpanKind::Code
        | SpanKind::CodeBlock
        | SpanKind::Url
        | SpanKind::Math
        | SpanKind::Html
        | SpanKind::FrontMatter => Some(span.start..span.end),
        SpanKind::Link | SpanKind::Image => {
            let written = text.get(span.start..span.end)?;
            // `](destination)` or `][label]`.
            let at = written.rfind("](").or_else(|| written.rfind("]["))?;
            Some(span.start + at + 1..span.end)
        }
        _ => None,
    }
}

/// `text` with each hidden byte replaced by a space.
pub(crate) fn mask(text: &str) -> String {
    let mut masked = vec![false; text.len()];
    for range in source_spans(text).iter().filter_map(|s| hidden(text, s)) {
        if let Some(bytes) = masked.get_mut(range) {
            bytes.fill(true);
        }
    }
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if masked[at] {
            out.extend(std::iter::repeat_n(' ', c.len_utf8()));
        } else {
            out.push(c);
        }
    }
    out
}
