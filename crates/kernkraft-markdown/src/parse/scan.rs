// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Scanners shared by the block and inline phases: HTML tags (CommonMark
//! 0.31.2 section 6.6), the starts and ends of HTML blocks (section 4.6), and
//! link labels, destinations and titles (sections 4.7 and 6.3). Each takes
//! bytes and returns how many it matched.

/// Section 4.6, condition 6: the block-level tag names.
const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

/// Section 4.6, condition 1: tags whose block ends at their closing tag.
const RAW_TAGS: &[&str] = &["pre", "script", "style", "textarea"];

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

fn starts_with_ignore_case(s: &[u8], prefix: &str) -> bool {
    s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// The kind (1 to 7) of HTML block that starts at `s`, a line from its first
/// non-space character. Kind 7 cannot interrupt a paragraph.
pub(crate) fn html_block_start(s: &[u8], interrupts_paragraph: bool) -> Option<u8> {
    if s.first() != Some(&b'<') {
        return None;
    }
    let rest = &s[1..];
    let tag_ends = |at: usize| matches!(rest.get(at), None | Some(b' ' | b'\t' | b'>'));
    for tag in RAW_TAGS {
        if starts_with_ignore_case(rest, tag) && tag_ends(tag.len()) {
            return Some(1);
        }
    }
    if rest.starts_with(b"!--") {
        return Some(2);
    }
    if rest.starts_with(b"?") {
        return Some(3);
    }
    if rest.first() == Some(&b'!') && rest.get(1).is_some_and(u8::is_ascii_alphabetic) {
        return Some(4);
    }
    if rest.starts_with(b"![CDATA[") {
        return Some(5);
    }
    let name_from = usize::from(rest.first() == Some(&b'/'));
    let name_len = rest[name_from..]
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    if name_len > 0 {
        let name = &rest[name_from..name_from + name_len];
        if BLOCK_TAGS
            .iter()
            .any(|t| name.eq_ignore_ascii_case(t.as_bytes()))
        {
            let after = &rest[name_from + name_len..];
            if matches!(after.first(), None | Some(b' ' | b'\t' | b'>')) || after.starts_with(b"/>")
            {
                return Some(6);
            }
        }
    }
    if !interrupts_paragraph {
        let len = open_tag(s).or_else(|| closing_tag(s))?;
        let name = &s[1 + usize::from(s.get(1) == Some(&b'/'))..];
        let is_raw = RAW_TAGS.iter().any(|t| {
            starts_with_ignore_case(name, t)
                && !name
                    .get(t.len())
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'-')
        });
        if !is_raw && s[len..].iter().all(|&b| b == b' ' || b == b'\t') {
            return Some(7);
        }
    }
    None
}

/// Whether `line` holds the end of an HTML block of kind 1 to 5.
pub(crate) fn html_block_end(kind: u8, line: &[u8]) -> bool {
    let has = |needle: &[u8]| line.windows(needle.len()).any(|w| w == needle);
    match kind {
        1 => RAW_TAGS.iter().any(|t| {
            let close = format!("</{t}>");
            line.windows(close.len())
                .any(|w| w.eq_ignore_ascii_case(close.as_bytes()))
        }),
        2 => has(b"-->"),
        3 => has(b"?>"),
        4 => has(b">"),
        5 => has(b"]]>"),
        _ => false,
    }
}

/// The length of a tag name at `s`: an ASCII letter, then letters, digits
/// and hyphens.
fn tag_name(s: &[u8]) -> Option<usize> {
    if !s.first()?.is_ascii_alphabetic() {
        return None;
    }
    Some(
        s.iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'-')
            .count(),
    )
}

/// Whitespace allowed inside a tag: spaces, tabs and at most one line
/// ending.
fn tag_ws(s: &[u8]) -> usize {
    let mut i = 0;
    let mut newlines = 0;
    while let Some(&b) = s.get(i) {
        if b == b'\n' || b == b'\r' {
            if newlines == 1 {
                break;
            }
            newlines += 1;
            if b == b'\r' && s.get(i + 1) == Some(&b'\n') {
                i += 1;
            }
        } else if b != b' ' && b != b'\t' {
            break;
        }
        i += 1;
    }
    i
}

/// An attribute at `s` (which starts at its leading whitespace).
fn attribute(s: &[u8]) -> Option<usize> {
    let ws = tag_ws(s);
    if ws == 0 {
        return None;
    }
    let mut i = ws;
    let first = *s.get(i)?;
    if !(first.is_ascii_alphabetic() || first == b'_' || first == b':') {
        return None;
    }
    i += 1;
    while s
        .get(i)
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
    {
        i += 1;
    }
    // An optional value: whitespace, `=`, whitespace, then the value.
    let before_value = i;
    let mut j = i + tag_ws(&s[i..]);
    if s.get(j) != Some(&b'=') {
        return Some(before_value);
    }
    j += 1;
    j += tag_ws(&s[j..]);
    match s.get(j) {
        Some(&q @ (b'"' | b'\'')) => {
            let end = s[j + 1..].iter().position(|&b| b == q)?;
            Some(j + 1 + end + 1)
        }
        Some(_) => {
            let len = s[j..]
                .iter()
                .take_while(|&&b| {
                    !is_ws(b) && !matches!(b, b'"' | b'\'' | b'=' | b'<' | b'>' | b'`')
                })
                .count();
            (len > 0).then_some(j + len)
        }
        None => None,
    }
}

/// An open tag at `s` (section 6.6): `<`, a tag name, attributes, optional
/// whitespace, an optional `/`, and `>`.
pub(crate) fn open_tag(s: &[u8]) -> Option<usize> {
    if s.first() != Some(&b'<') {
        return None;
    }
    let mut i = 1 + tag_name(&s[1..])?;
    while let Some(len) = attribute(&s[i..]) {
        i += len;
    }
    i += tag_ws(&s[i..]);
    if s.get(i) == Some(&b'/') {
        i += 1;
    }
    (s.get(i) == Some(&b'>')).then_some(i + 1)
}

/// A closing tag at `s`: `</`, a tag name, optional whitespace, and `>`.
pub(crate) fn closing_tag(s: &[u8]) -> Option<usize> {
    if !s.starts_with(b"</") {
        return None;
    }
    let mut i = 2 + tag_name(&s[2..])?;
    i += tag_ws(&s[i..]);
    (s.get(i) == Some(&b'>')).then_some(i + 1)
}

/// A link label at `s` (section 4.7): `[`, at most 999 characters with no
/// unescaped bracket and at least one that is not whitespace, `]`. Returns
/// the length with the brackets.
pub(crate) fn link_label(s: &[u8]) -> Option<usize> {
    if s.first() != Some(&b'[') {
        return None;
    }
    let mut i = 1;
    let mut chars = 0;
    let mut nonblank = false;
    while let Some(&b) = s.get(i) {
        match b {
            b']' => return (nonblank && chars <= 999).then_some(i + 1),
            b'[' => return None,
            b'\\' if s.get(i + 1).is_some_and(u8::is_ascii_punctuation) => {
                i += 2;
                chars += 2;
                nonblank = true;
                continue;
            }
            _ => {
                if !is_ws(b) {
                    nonblank = true;
                }
            }
        }
        // Count characters, not bytes: a UTF-8 continuation byte is not one.
        if b & 0xC0 != 0x80 {
            chars += 1;
        }
        if chars > 999 {
            return None;
        }
        i += 1;
    }
    None
}

/// A link destination at `s` (section 6.3): `<...>` with no line ending or
/// unescaped `<` or `>`, or a run with no space or control character whose
/// unescaped parentheses balance. Returns the length and the destination
/// as written (without the angle brackets).
pub(crate) fn link_destination(s: &[u8]) -> Option<(usize, &[u8])> {
    if s.first() == Some(&b'<') {
        let mut i = 1;
        while let Some(&b) = s.get(i) {
            match b {
                b'>' => return Some((i + 1, &s[1..i])),
                b'<' | b'\n' | b'\r' => return None,
                b'\\' if s.get(i + 1).is_some_and(u8::is_ascii_punctuation) => i += 2,
                _ => i += 1,
            }
        }
        return None;
    }
    let mut i = 0;
    let mut depth = 0usize;
    while let Some(&b) = s.get(i) {
        match b {
            b'\\' if s.get(i + 1).is_some_and(u8::is_ascii_punctuation) => {
                i += 2;
                continue;
            }
            b'(' => {
                depth += 1;
                if depth > 32 {
                    return None;
                }
            }
            b')' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            _ if b <= b' ' || b == 0x7f => break,
            _ => {}
        }
        i += 1;
    }
    (i > 0 && depth == 0).then_some((i, &s[..i]))
}

/// A link title at `s` (section 6.3): `"..."`, `'...'` or `(...)`, with
/// escaped delimiters allowed inside. Returns the length and the title as
/// written (without the delimiters).
pub(crate) fn link_title(s: &[u8]) -> Option<(usize, &[u8])> {
    let open = *s.first()?;
    let close = match open {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut i = 1;
    while let Some(&b) = s.get(i) {
        if b == b'\\' && s.get(i + 1).is_some_and(u8::is_ascii_punctuation) {
            i += 2;
            continue;
        }
        if b == close {
            return Some((i + 1, &s[1..i]));
        }
        if open == b'(' && b == b'(' {
            return None;
        }
        i += 1;
    }
    None
}
