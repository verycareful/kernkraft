// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Link reference definitions (CommonMark 0.31.2, section 4.7): taken from
//! the start of a paragraph when it closes, and kept by their normalised
//! label for the inline phase.

use std::collections::HashMap;

use super::scan::{link_destination, link_label, link_title};

/// A definition's destination and title, as written (escapes and character
/// references are resolved when the link is written).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinkRef {
    pub url: String,
    pub title: String,
}

/// The definitions of a document by normalised label; the first one of a
/// label wins.
pub(crate) type RefMap = HashMap<String, LinkRef>;

/// A label as definitions and references are matched (section 4.7): without
/// its brackets, trimmed, each run of whitespace one space, and case folded.
pub(crate) fn normalize_label(label: &str) -> String {
    let inner = label
        .strip_prefix('[')
        .and_then(|l| l.strip_suffix(']'))
        .unwrap_or(label);
    let mut out = String::with_capacity(inner.len());
    for word in inner.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    fold_case(&out)
}

/// Unicode case folding of `s`, as far as matching labels needs it.
fn fold_case(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

fn spaces_and_one_newline(s: &[u8]) -> (usize, bool) {
    let mut i = 0;
    let mut newline = false;
    while let Some(&b) = s.get(i) {
        match b {
            b' ' | b'\t' => {}
            b'\n' if !newline => newline = true,
            _ => break,
        }
        i += 1;
    }
    (i, newline)
}

/// Whether `s` is only spaces and tabs up to a line ending or its end;
/// returns the length up to and including that line ending.
fn rest_of_line_blank(s: &[u8]) -> Option<usize> {
    let mut i = 0;
    while let Some(&b) = s.get(i) {
        match b {
            b' ' | b'\t' => i += 1,
            b'\n' => return Some(i + 1),
            _ => return None,
        }
    }
    Some(i)
}

/// One definition at the start of `s`: its length and its parts.
fn definition(s: &[u8]) -> Option<(usize, String, LinkRef)> {
    let label_len = link_label(s)?;
    if s.get(label_len) != Some(&b':') {
        return None;
    }
    let label = std::str::from_utf8(&s[..label_len]).ok()?;
    let mut i = label_len + 1;
    i += spaces_and_one_newline(&s[i..]).0;
    let (dest_len, dest) = link_destination(&s[i..])?;
    if dest_len == 0 {
        return None;
    }
    let url = String::from_utf8_lossy(dest).into_owned();
    i += dest_len;
    let after_dest = i;

    // A title, separated from the destination by whitespace.
    let (ws, _) = spaces_and_one_newline(&s[i..]);
    if ws > 0 {
        if let Some((title_len, title)) = link_title(&s[i + ws..]) {
            // A line between two line endings of the title may not be
            // blank.
            let lines: Vec<&[u8]> = title.split(|&b| b == b'\n').collect();
            let blank_line_inside = lines.len() > 2
                && lines[1..lines.len() - 1]
                    .iter()
                    .any(|line| line.iter().all(|&b| b == b' ' || b == b'\t'));
            if !blank_line_inside {
                if let Some(end) = rest_of_line_blank(&s[i + ws + title_len..]) {
                    let total = i + ws + title_len + end;
                    let title = String::from_utf8_lossy(title).into_owned();
                    return Some((total, normalize_label(label), LinkRef { url, title }));
                }
            }
        }
    }
    // No title: the destination ends its line.
    let end = rest_of_line_blank(&s[after_dest..])?;
    Some((
        after_dest + end,
        normalize_label(label),
        LinkRef {
            url,
            title: String::new(),
        },
    ))
}

/// Takes the definitions at the start of a paragraph's `content` into
/// `refs`, and returns how many bytes of `content` they used.
pub(crate) fn take_definitions(content: &str, refs: &mut RefMap) -> usize {
    let bytes = content.as_bytes();
    let mut used = 0;
    while let Some((len, label, def)) = definition(&bytes[used..]) {
        if label.is_empty() {
            break;
        }
        refs.entry(label).or_insert(def);
        used += len;
    }
    used
}

#[cfg(test)]
mod tests {
    use super::{normalize_label, take_definitions, LinkRef, RefMap};

    fn defs(content: &str) -> (usize, RefMap) {
        let mut refs = RefMap::new();
        let used = take_definitions(content, &mut refs);
        (used, refs)
    }

    fn link(url: &str, title: &str) -> LinkRef {
        LinkRef {
            url: url.to_owned(),
            title: title.to_owned(),
        }
    }

    /// Section 4.7, examples 192 to 196: destination and title on one line or
    /// over several, a title over several lines, `<>` for an empty one.
    #[test]
    fn definitions() {
        let (used, refs) = defs("[foo]: /url \"title\"\n");
        assert_eq!(used, 20);
        assert_eq!(refs["foo"], link("/url", "title"));

        let (_, refs) = defs("[foo]: \n/url  \n'the title'  \n");
        assert_eq!(refs["foo"], link("/url", "the title"));

        let (_, refs) = defs("[foo]: /url '\ntitle\nline1\nline2\n'\n");
        assert_eq!(refs["foo"], link("/url", "\ntitle\nline1\nline2\n"));

        let (_, refs) = defs("[foo]: <>\n");
        assert_eq!(refs["foo"], link("", ""));

        let (_, refs) = defs("[Foo bar]:\n<my url>\n'title'\n");
        assert_eq!(refs["foo bar"], link("my url", "title"));
    }

    /// Example 197: a blank line inside the title ends the definition early,
    /// so it is no definition. Examples 199 and 201: no destination, or text
    /// after the destination on its line.
    #[test]
    fn not_definitions() {
        assert_eq!(defs("[foo]: /url 'title\n\nwith blank line'\n").0, 0);
        assert_eq!(defs("[foo]:\n").0, 0);
        assert_eq!(defs("[foo]: <bar>(baz)\n").0, 0);
        assert_eq!(defs("[foo]: /url \"title\" ok\n").0, 0);
    }

    /// Example 204: the first definition of a label wins. Example 205: labels
    /// match without regard to case.
    #[test]
    fn first_wins_and_case_is_folded() {
        let (used, refs) = defs("[foo]: first\n[FOO]: second\nrest\n");
        assert_eq!(used, "[foo]: first\n[FOO]: second\n".len());
        assert_eq!(refs["foo"], link("first", ""));
        assert_eq!(normalize_label("[  Foo \n  BAR ]"), "foo bar");
    }

    /// Example 209: a title that is not followed by the end of its line is
    /// not a title, and the definition ends with its destination when the
    /// title started on the next line.
    #[test]
    fn title_on_the_next_line_may_be_text() {
        let (used, refs) = defs("[foo]: /url\n\"title\" ok\n");
        assert_eq!(used, "[foo]: /url\n".len());
        assert_eq!(refs["foo"], link("/url", ""));
    }
}
