// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! GitHub's autolink extension (GFM 0.29, section 6.9): `www.` addresses,
//! `http://`, `https://` and `ftp://` URLs and email addresses in text become
//! links, without `<` and `>`. Found in the text nodes once the inlines are
//! read, outside links and code.

use super::{Kind, NodeId, Tree};

/// Turns the addresses in every text node outside a link into links.
pub(super) fn autolink(tree: &mut Tree) {
    merge_adjacent_texts(tree);
    for id in texts_outside_links(tree) {
        split_text(tree, id);
    }
}

/// Joins text nodes that follow each other (a delimiter run that stayed
/// text is a node of its own), so an address is seen whole.
fn merge_adjacent_texts(tree: &mut Tree) {
    for id in 0..tree.nodes.len() {
        if tree.nodes[id].parent.is_none() || !matches!(tree.nodes[id].kind, Kind::Text(_)) {
            continue;
        }
        while let Some(next) = tree.nodes[id].next {
            let Kind::Text(more) = &tree.nodes[next].kind else {
                break;
            };
            let more = more.clone();
            if let Kind::Text(text) = &mut tree.nodes[id].kind {
                text.push_str(&more);
            }
            tree.unlink(next);
        }
    }
}

/// The text nodes not inside a link or image, found walking down from the
/// root with a stack of its own, so the time does not grow with the depth.
fn texts_outside_links(tree: &Tree) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![super::ROOT];
    while let Some(id) = stack.pop() {
        match tree.nodes[id].kind {
            Kind::Text(_) => out.push(id),
            Kind::Link { .. } | Kind::Image { .. } => {}
            _ => {
                // In document order: the first child is taken first.
                let from = stack.len();
                stack.extend(tree.children(id));
                stack[from..].reverse();
            }
        }
    }
    out
}

/// Whether an address may start right at the beginning of text node `id`:
/// at the start of a line or of the block, or after an inline that ended
/// with a delimiter.
fn start_allowed(tree: &Tree, id: NodeId) -> bool {
    match tree.nodes[id].prev {
        None => true,
        Some(prev) => match &tree.nodes[prev].kind {
            Kind::Text(t) => t.chars().next_back().is_none_or(allowed_before),
            Kind::Code(_) | Kind::HtmlInline(_) | Kind::Link { .. } | Kind::Image { .. } => false,
            _ => true,
        },
    }
}

/// An address may follow whitespace, `*`, `_`, `~` or `(`.
fn allowed_before(c: char) -> bool {
    c.is_whitespace() || matches!(c, '*' | '_' | '~' | '(')
}

fn split_text(tree: &mut Tree, id: NodeId) {
    let Kind::Text(text) = tree.nodes[id].kind.clone() else {
        return;
    };
    let at_start = start_allowed(tree, id);
    let mut pieces: Vec<(String, Option<String>)> = Vec::new();
    let mut plain_from = 0;
    let mut i = 0;
    while i < text.len() {
        let prev = text[..i].chars().next_back();
        let url_allowed = match prev {
            None => at_start,
            Some(c) => allowed_before(c),
        };
        // An email address starts where its local part does, not inside it.
        let email_allowed = !prev.is_some_and(is_local_char);
        // A scheme starts where letters do, after any other character, as
        // cmark-gfm finds it.
        let scheme_allowed = !prev.is_some_and(|c| c.is_ascii_alphabetic());
        let found = address_at(&text[i..], url_allowed, scheme_allowed, email_allowed);
        match found {
            Some((len, url)) => {
                if plain_from < i {
                    pieces.push((text[plain_from..i].to_owned(), None));
                }
                pieces.push((text[i..i + len].to_owned(), Some(url)));
                i += len;
                plain_from = i;
            }
            None => i += text[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    if pieces.is_empty() {
        return;
    }
    if plain_from < text.len() {
        pieces.push((text[plain_from..].to_owned(), None));
    }
    // The first piece takes the node's place; the others follow it.
    let mut last = id;
    for (n, (piece, url)) in pieces.into_iter().enumerate() {
        let node = if n == 0 {
            tree.nodes[id].kind = Kind::Text(String::new());
            id
        } else {
            tree.insert_after(last, Kind::Text(String::new()))
        };
        match url {
            None => tree.nodes[node].kind = Kind::Text(piece),
            Some(url) => {
                tree.nodes[node].kind = Kind::Link {
                    url,
                    title: String::new(),
                };
                let start = tree.nodes[node].start;
                tree.append(node, Kind::Text(piece), start);
            }
        }
        last = node;
    }
}

/// The addresses in `text` as the extension finds them in a text node
/// that starts it: each address's byte range. For an editor's colouring,
/// which reads the source and not the text nodes.
pub(crate) fn addresses(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let prev = text[..i].chars().next_back();
        let url_allowed = prev.is_none_or(allowed_before);
        let email_allowed = !prev.is_some_and(is_local_char);
        let scheme_allowed = !prev.is_some_and(|c| c.is_ascii_alphabetic());
        match address_at(&text[i..], url_allowed, scheme_allowed, email_allowed) {
            Some((len, _)) => {
                out.push((i, i + len));
                i += len;
            }
            None => i += text[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

fn is_local_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+')
}

/// An address at the start of `s`: its length and the URL it links to.
fn address_at(
    s: &str,
    url_allowed: bool,
    scheme_allowed: bool,
    email_allowed: bool,
) -> Option<(usize, String)> {
    let lower = |p: &str| {
        s.as_bytes()
            .get(..p.len())
            .is_some_and(|b| b.eq_ignore_ascii_case(p.as_bytes()))
    };
    if url_allowed && lower("www.") {
        let len = url_len(s, 0)?;
        return Some((len, format!("http://{}", &s[..len])));
    }
    for scheme in ["http://", "https://", "ftp://"] {
        if scheme_allowed && lower(scheme) {
            let len = url_len(s, scheme.len())?;
            return Some((len, s[..len].to_owned()));
        }
    }
    if !email_allowed {
        return None;
    }
    let len = email_len(s)?;
    Some((len, format!("mailto:{}", &s[..len])))
}

/// The length of a URL whose domain starts at byte `domain_from` of `s`:
/// a valid domain, then anything up to a space or `<`, less the trailing
/// punctuation the extension leaves out.
fn url_len(s: &str, domain_from: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut end = domain_from;
    while end < bytes.len() && !bytes[end].is_ascii_whitespace() && bytes[end] != b'<' {
        end += 1;
    }
    let end = trim_trailing(&s[..end]);
    let domain_len = s.as_bytes()[domain_from..end]
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        .count();
    let domain = s[domain_from..domain_from + domain_len].trim_end_matches('.');
    valid_domain(domain).then_some(end)
}

/// Segments of letters, digits, `_` and `-` separated by periods: at least
/// one period, and no `_` in the last two segments.
fn valid_domain(domain: &str) -> bool {
    let segments: Vec<&str> = domain.split('.').collect();
    segments.len() >= 2
        && segments.iter().all(|seg| !seg.is_empty())
        && segments[segments.len() - 2..]
            .iter()
            .all(|seg| !seg.contains('_'))
}

/// The end of `s` with trailing `?!.,:*_~` left out, unmatched closing
/// parentheses left out, and a final `&name;` left out, until none applies.
fn trim_trailing(s: &str) -> usize {
    let mut end = s.len();
    loop {
        let cur = &s[..end];
        let Some(last) = cur.chars().next_back() else {
            return end;
        };
        if matches!(last, '?' | '!' | '.' | ',' | ':' | '*' | '_' | '~')
            || (last == ')' && cur.matches(')').count() > cur.matches('(').count())
        {
            end -= 1;
        } else if last == ';' {
            let before = &cur[..cur.len() - 1];
            let name = before
                .bytes()
                .rev()
                .take_while(u8::is_ascii_alphanumeric)
                .count();
            if name > 0 && before.as_bytes().get(before.len() - name - 1) == Some(&b'&') {
                end = before.len() - name - 1;
            } else {
                return end;
            }
        } else {
            return end;
        }
    }
}

/// The length of an email address at the start of `s`: letters, digits and
/// `.-_+`, `@`, then segments of letters, digits, `-` and `_` separated by
/// periods (at least one), not ending in `-` or `_`; a final `.` is left out.
fn email_len(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let local = bytes
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
        .count();
    if local == 0 || bytes.get(local) != Some(&b'@') {
        return None;
    }
    let from = local + 1;
    let mut end = from
        + bytes[from..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
            .count();
    while end > from && bytes[end - 1] == b'.' {
        end -= 1;
    }
    let domain = &s[from..end];
    if !domain.contains('.') || domain.ends_with(['-', '_']) || domain.split('.').any(str::is_empty)
    {
        return None;
    }
    Some(end)
}

#[cfg(test)]
mod tests {
    use crate::parse::{parse, Extensions};
    use crate::write::{write_html, WriteOptions};

    fn html(source: &str) -> String {
        write_html(&parse(source, Extensions::all()), WriteOptions::default())
    }

    /// A URL with a port (Kern Android's case), an address inside emphasis,
    /// none inside a word or inside a link.
    #[test]
    fn addresses() {
        assert_eq!(
            html("See https://example.com:8080/path\n"),
            "<p>See <a href=\"https://example.com:8080/path\">https://example.com:8080/path</a></p>\n"
        );
        assert_eq!(
            html("*www.example.org*\n"),
            "<p><em><a href=\"http://www.example.org\">www.example.org</a></em></p>\n"
        );
        assert_eq!(html("xwww.example.org\n"), "<p>xwww.example.org</p>\n");
        assert_eq!(
            html("[www.example.org](/a)\n"),
            "<p><a href=\"/a\">www.example.org</a></p>\n"
        );
        assert_eq!(html("http://localhost\n"), "<p>http://localhost</p>\n");
    }

    /// A URL with a scheme links after any character but a letter, as
    /// cmark-gfm finds it: here after `<`, where `www.` would not.
    #[test]
    fn scheme_after_punctuation() {
        assert_eq!(
            html("<https://foo.bar/baz bim>\n"),
            "<p>&lt;<a href=\"https://foo.bar/baz\">https://foo.bar/baz</a> bim&gt;</p>\n"
        );
        assert_eq!(html("xhttps://foo.bar\n"), "<p>xhttps://foo.bar</p>\n");
    }

    /// Text that is not ASCII is looked through a character at a time.
    #[test]
    fn text_that_is_not_ascii() {
        assert_eq!(
            html("a\u{3c6}\u{3c6}\u{3c6}\n"),
            "<p>a\u{3c6}\u{3c6}\u{3c6}</p>\n"
        );
    }
}
