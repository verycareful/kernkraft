// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The `src` of each `<img>` tag in a piece of raw HTML, so that an image a
//! document writes as HTML (often to give it a width) is inlined like a
//! Markdown image. The scan reads tags as HTML does: attribute values in
//! quotes may hold `>`, names are matched in any case, and nothing inside a
//! comment or inside `script`, `style` or `textarea` is a tag.

use std::ops::Range;

use crate::parse::entity::reference;

/// One `src` attribute of an `<img>` tag.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ImgSrc {
    /// The value in the HTML, with its quotes if it has them.
    pub span: Range<usize>,
    /// The value with its character references decoded.
    pub value: String,
}

/// The `src` of every `<img>` tag in `html`, in order. A tag with two
/// `src` attributes counts the first, as a browser does.
pub(crate) fn img_sources(html: &str) -> Vec<ImgSrc> {
    let b = html.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        if html[i..].starts_with("<!--") {
            i = html[i + 4..]
                .find("-->")
                .map_or(b.len(), |at| i + 4 + at + 3);
            continue;
        }
        let name_end = i
            + 1
            + b[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric())
                .count();
        let name = &html[i + 1..name_end];
        if name.is_empty() || !b[i + 1].is_ascii_alphabetic() {
            i += 1;
            continue;
        }
        let (end, src) = attributes(html, name_end, name.eq_ignore_ascii_case("img"));
        out.extend(src);
        i = end;
        if let Some(raw) = ["script", "style", "textarea"]
            .into_iter()
            .find(|raw| name.eq_ignore_ascii_case(raw))
        {
            i = close_tag(html, i, raw);
        }
    }
    out
}

/// Reads the attributes of a tag from `at` (just after its name) to the end
/// of the tag; returns the index after the tag and, when `want_src`, its
/// first `src` attribute.
fn attributes(html: &str, mut at: usize, want_src: bool) -> (usize, Option<ImgSrc>) {
    let b = html.as_bytes();
    let mut src = None;
    loop {
        while at < b.len() && b[at].is_ascii_whitespace() {
            at += 1;
        }
        match b.get(at) {
            None => return (b.len(), src),
            Some(b'>') => return (at + 1, src),
            Some(b'/') => {
                at += 1;
                continue;
            }
            _ => {}
        }
        let name_start = at;
        while at < b.len() && !b[at].is_ascii_whitespace() && !matches!(b[at], b'=' | b'>' | b'/') {
            at += 1;
        }
        if at == name_start {
            // A stray `=`: skip it, so the scan always moves on.
            at += 1;
            continue;
        }
        let name = &html[name_start..at];
        let mut look = at;
        while look < b.len() && b[look].is_ascii_whitespace() {
            look += 1;
        }
        if b.get(look) != Some(&b'=') {
            continue;
        }
        at = look + 1;
        while at < b.len() && b[at].is_ascii_whitespace() {
            at += 1;
        }
        let (span, raw) = match b.get(at) {
            Some(&quote @ (b'"' | b'\'')) => {
                let close = html[at + 1..]
                    .find(char::from(quote))
                    .map_or(b.len(), |len| at + 1 + len);
                let span = at..(close + 1).min(b.len());
                let raw = &html[at + 1..close];
                at = span.end;
                (span, raw)
            }
            _ => {
                let start = at;
                while at < b.len() && !b[at].is_ascii_whitespace() && b[at] != b'>' {
                    at += 1;
                }
                (start..at, &html[start..at])
            }
        };
        if want_src && src.is_none() && name.eq_ignore_ascii_case("src") {
            src = Some(ImgSrc {
                span,
                value: decode_references(raw),
            });
        }
    }
}

/// The index after the closing tag of a raw text element (`</script>` and
/// the like, in any case), or the end of `html`.
fn close_tag(html: &str, from: usize, name: &str) -> usize {
    let b = html.as_bytes();
    let mut at = from;
    while let Some(found) = html[at..].find("</") {
        let start = at + found + 2;
        let end = start + name.len();
        if b.get(start..end)
            .is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()))
        {
            return html[end..].find('>').map_or(b.len(), |len| end + len + 1);
        }
        at = start;
    }
    b.len()
}

/// `text` with its character references (`&amp;`, `&#32;`) decoded.
fn decode_references(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match reference(rest) {
            Some((len, decoded)) => {
                out.push_str(&decoded);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(html: &str) -> Vec<String> {
        img_sources(html).into_iter().map(|s| s.value).collect()
    }

    #[test]
    fn quoted_unquoted_and_any_case() {
        assert_eq!(
            values(r#"<img src="a.png"> <IMG width=3 SRC='b c.png'/> <img src=d.png>"#),
            ["a.png", "b c.png", "d.png"]
        );
    }

    #[test]
    fn spans_take_the_quotes() {
        let html = r#"<img alt="x > y" src="a.png" width="10">"#;
        let found = img_sources(html);
        assert_eq!(found.len(), 1);
        assert_eq!(&html[found[0].span.clone()], "\"a.png\"");
        let html = "<img src=a.png>";
        assert_eq!(&html[img_sources(html)[0].span.clone()], "a.png");
    }

    #[test]
    fn only_src_on_img() {
        assert_eq!(
            values(
                r#"<img data-src="a.png" srcset="b.png 2x"> <video src="c.mp4"> <imgx src="d.png">"#
            ),
            Vec::<String>::new()
        );
        assert_eq!(values(r#"<img src="a.png" src="b.png">"#), ["a.png"]);
    }

    #[test]
    fn comments_and_raw_text_hold_no_tags() {
        let html = r#"<!-- <img src="a.png"> --><script>"<img src='b.png'>"</script><STYLE>x</style><img src="c.png"><textarea><img src="d.png"></TEXTAREA>"#;
        assert_eq!(values(html), ["c.png"]);
    }

    #[test]
    fn references_decoded() {
        assert_eq!(values(r#"<img src="a&amp;b&#32;c.png">"#), ["a&b c.png"]);
        assert_eq!(values(r#"<img src="a&nosuch;b.png">"#), ["a&nosuch;b.png"]);
    }

    #[test]
    fn linear_on_hostile_input() {
        let n = 30_000;
        for html in [
            "<img src=a.png ".repeat(n),
            "<script></scrip".repeat(n),
            "<!-- <img src=\"a\"".repeat(n),
            "<a b=\"<img src=x>".repeat(n),
            "<img src=a.png>".repeat(n),
        ] {
            let started = std::time::Instant::now();
            let _ = img_sources(&html);
            assert!(started.elapsed() < std::time::Duration::from_secs(3));
        }
        assert_eq!(img_sources(&"<img src=a.png>".repeat(n)).len(), n);
    }

    #[test]
    fn unfinished_tags_end_the_scan() {
        assert_eq!(values(r#"<img src="a.png"#), ["a.png"]);
        assert_eq!(values("<img src="), [""]);
        assert_eq!(values("<img = = src=x.png"), ["x.png"]);
        assert_eq!(values("< img src=a.png> <1 <"), Vec::<String>::new());
    }
}
