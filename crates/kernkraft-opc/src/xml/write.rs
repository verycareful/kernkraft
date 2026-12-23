// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Writing the tree back, and the escaping of what an edit puts in it.

use super::{Content, Encoding, NodeId, XmlDoc};

pub(super) fn document(doc: &XmlDoc) -> Vec<u8> {
    let mut out = doc.prolog.clone();
    element(doc, doc.root, &mut out);
    out.push_str(&doc.epilog);
    let utf16 = |unit: fn(u16) -> [u8; 2]| {
        std::iter::once(0xFEFF)
            .chain(out.encode_utf16())
            .flat_map(unit)
            .collect()
    };
    match doc.encoding {
        Encoding::Utf8 { marked: false } => out.into_bytes(),
        Encoding::Utf8 { marked: true } => [&[0xEF, 0xBB, 0xBF], out.as_bytes()].concat(),
        Encoding::Utf16Le => utf16(u16::to_le_bytes),
        Encoding::Utf16Be => utf16(u16::to_be_bytes),
    }
}

fn qualified(prefix: &str, local: &str, out: &mut String) {
    if !prefix.is_empty() {
        out.push_str(prefix);
        out.push(':');
    }
    out.push_str(local);
}

fn element(doc: &XmlDoc, id: NodeId, out: &mut String) {
    let element = doc.element(id);
    out.push('<');
    qualified(&element.prefix, &element.local, out);
    for attribute in &element.attributes {
        out.push_str(&attribute.lead);
        qualified(&attribute.prefix, &attribute.local, out);
        out.push_str(&attribute.equals);
        out.push(attribute.quote);
        out.push_str(&attribute.raw);
        out.push(attribute.quote);
    }
    out.push_str(&element.tail);
    if element.end_tag.is_none() && element.content.is_empty() {
        out.push_str("/>");
        return;
    }
    out.push('>');
    for content in &element.content {
        match content {
            Content::Element(child) => self::element(doc, *child, out),
            Content::Other { raw, .. } => out.push_str(raw),
        }
    }
    match &element.end_tag {
        Some(end_tag) => out.push_str(end_tag),
        None => {
            out.push_str("</");
            qualified(&element.prefix, &element.local, out);
            out.push('>');
        }
    }
}

/// Text as it is written between tags. `>` is escaped so that `]]>` never
/// appears, and a carriage return so that it is not read as a line end.
pub(super) fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\r', "&#13;")
}

/// A value as it is written between `quote`s. The space characters are
/// written as references, or they would be read back as plain spaces.
pub(super) fn escape_value(value: &str, quote: char) -> String {
    let quoted = if quote == '"' { "&quot;" } else { "&apos;" };
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace(quote, quoted)
        .replace('\t', "&#9;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
}
