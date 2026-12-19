// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Phase 2: inlines (CommonMark 0.31.2, section 6).
//!
//! The text of each paragraph and heading is read left to right into
//! inline nodes: text, code spans, raw HTML, autolinks and line breaks.

use super::entity::reference;
use super::scan::{closing_tag, open_tag};
use super::{Kind, NodeId, Tree};

/// Replaces the one text child of each paragraph and heading with its
/// inlines.
pub(super) fn parse_inlines(tree: &mut Tree) {
    for id in 0..tree.nodes.len() {
        if !matches!(tree.nodes[id].kind, Kind::Paragraph | Kind::Heading { .. }) {
            continue;
        }
        let Some(child) = tree.nodes[id].first_child else {
            continue;
        };
        let Kind::Text(text) = std::mem::replace(&mut tree.nodes[child].kind, Kind::SoftBreak)
        else {
            continue;
        };
        tree.nodes[id].first_child = None;
        tree.nodes[id].last_child = None;
        // Spaces and tabs at the end of the block are not part of it; a
        // heading's at its start neither.
        let text = text.trim_end_matches(['\n', ' ', '\t']);
        let text = if matches!(tree.nodes[id].kind, Kind::Heading { .. }) {
            text.trim_start_matches([' ', '\t'])
        } else {
            text
        };
        let mut parser = Inlines {
            tree,
            parent: id,
            text,
            pos: 0,
            pending_text: String::new(),
        };
        parser.run();
    }
}

struct Inlines<'t, 's> {
    tree: &'t mut Tree,
    parent: NodeId,
    text: &'s str,
    pos: usize,
    /// Text read but not yet added as a node.
    pending_text: String,
}

/// The bytes that may start something other than text.
fn is_special(b: u8) -> bool {
    matches!(b, b'\n' | b'\\' | b'`' | b'&' | b'<')
}

impl Inlines<'_, '_> {
    fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    fn rest(&self) -> &str {
        &self.text[self.pos..]
    }

    fn flush_text(&mut self) {
        if !self.pending_text.is_empty() {
            let text = std::mem::take(&mut self.pending_text);
            self.append(Kind::Text(text));
        }
    }

    fn append(&mut self, kind: Kind) -> NodeId {
        let start = self.tree.nodes[self.parent].start;
        self.tree.append(self.parent, kind, start)
    }

    fn run(&mut self) {
        while self.pos < self.text.len() {
            let b = self.bytes()[self.pos];
            match b {
                b'\n' => self.line_ending(),
                b'\\' => self.backslash(),
                b'`' => self.code_span(),
                b'&' => self.entity(),
                b'<' => self.angle(),
                _ => {
                    let len = self.bytes()[self.pos..]
                        .iter()
                        .position(|&c| is_special(c))
                        .unwrap_or(self.text.len() - self.pos);
                    let text = &self.text[self.pos..self.pos + len];
                    self.pending_text.push_str(text);
                    self.pos += len;
                }
            }
        }
        self.flush_text();
    }

    /// A line ending: a hard break after two or more spaces, else a soft
    /// break; the spaces before it and at the start of the next line go
    /// (section 6.7, 6.8).
    fn line_ending(&mut self) {
        let trailing = self.pending_text.len() - self.pending_text.trim_end_matches(' ').len();
        self.pending_text
            .truncate(self.pending_text.len() - trailing);
        self.flush_text();
        self.append(if trailing >= 2 {
            Kind::LineBreak
        } else {
            Kind::SoftBreak
        });
        self.pos += 1;
        self.skip_leading_spaces();
    }

    fn skip_leading_spaces(&mut self) {
        while self
            .bytes()
            .get(self.pos)
            .is_some_and(|&b| b == b' ' || b == b'\t')
        {
            self.pos += 1;
        }
    }

    /// A backslash escapes ASCII punctuation; before a line ending it is a
    /// hard break; otherwise it is itself (section 2.4).
    fn backslash(&mut self) {
        match self.bytes().get(self.pos + 1) {
            Some(b'\n') => {
                self.flush_text();
                self.append(Kind::LineBreak);
                self.pos += 2;
                self.skip_leading_spaces();
            }
            Some(&c) if c.is_ascii_punctuation() => {
                self.pending_text.push(char::from(c));
                self.pos += 2;
            }
            _ => {
                self.pending_text.push('\\');
                self.pos += 1;
            }
        }
    }

    fn entity(&mut self) {
        match reference(self.rest()) {
            Some((len, text)) => {
                self.pending_text.push_str(&text);
                self.pos += len;
            }
            None => {
                self.pending_text.push('&');
                self.pos += 1;
            }
        }
    }

    /// A code span (section 6.1): a run of backticks, then text, then a run
    /// of exactly as many. Line endings become spaces, and one space on each
    /// side goes if both sides have one and the code is not all spaces.
    fn code_span(&mut self) {
        let open = self.bytes()[self.pos..]
            .iter()
            .take_while(|&&b| b == b'`')
            .count();
        let after = self.pos + open;
        let mut i = after;
        let bytes = self.bytes();
        while i < bytes.len() {
            if bytes[i] == b'`' {
                let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                if run == open {
                    let code: String = self.text[after..i]
                        .chars()
                        .map(|c| if c == '\n' { ' ' } else { c })
                        .collect();
                    let code = if code.len() >= 2
                        && code.starts_with(' ')
                        && code.ends_with(' ')
                        && !code.bytes().all(|b| b == b' ')
                    {
                        code[1..code.len() - 1].to_owned()
                    } else {
                        code
                    };
                    self.flush_text();
                    self.append(Kind::Code(code));
                    self.pos = i + run;
                    return;
                }
                i += run;
            } else {
                i += 1;
            }
        }
        // No closing run: the backticks are text.
        self.pending_text.push_str(&self.text[self.pos..after]);
        self.pos = after;
    }

    /// `<`: an autolink, raw HTML, or a `<`.
    fn angle(&mut self) {
        let rest = &self.bytes()[self.pos..];
        if let Some((len, url, email)) = autolink(rest) {
            let text = self.text[self.pos + 1..self.pos + 1 + url.len()].to_owned();
            let href = if email {
                format!("mailto:{text}")
            } else {
                text.clone()
            };
            self.flush_text();
            let link = self.append(Kind::Link {
                url: href,
                title: String::new(),
            });
            let start = self.tree.nodes[self.parent].start;
            self.tree.append(link, Kind::Text(text), start);
            self.pos += len;
            return;
        }
        if let Some(len) = raw_html(rest) {
            let html = self.text[self.pos..self.pos + len].to_owned();
            self.flush_text();
            self.append(Kind::HtmlInline(html));
            self.pos += len;
            return;
        }
        self.pending_text.push('<');
        self.pos += 1;
    }
}

/// An autolink at `s` (section 6.5): `<`, an absolute URI or an email
/// address, `>`. Returns the length, the address, and whether it is an
/// email address.
fn autolink(s: &[u8]) -> Option<(usize, &[u8], bool)> {
    let end = s.iter().position(|&b| b == b'>')?;
    let inner = &s[1..end];
    if is_uri(inner) {
        return Some((end + 1, inner, false));
    }
    if is_email(inner) {
        return Some((end + 1, inner, true));
    }
    None
}

fn is_uri(s: &[u8]) -> bool {
    let Some(colon) = s.iter().position(|&b| b == b':') else {
        return false;
    };
    let scheme = &s[..colon];
    (2..=32).contains(&scheme.len())
        && scheme[0].is_ascii_alphabetic()
        && scheme[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
        && s[colon + 1..]
            .iter()
            .all(|&b| b > b' ' && b != b'<' && b != b'>' && b != 0x7f)
}

fn is_email(s: &[u8]) -> bool {
    let Some(at) = s.iter().position(|&b| b == b'@') else {
        return false;
    };
    let (local, domain) = (&s[..at], &s[at + 1..]);
    let local_ok = !local.is_empty()
        && local
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(b));
    let domain_ok = !domain.is_empty()
        && domain.split(|&b| b == b'.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label[0].is_ascii_alphanumeric()
                && label[label.len() - 1].is_ascii_alphanumeric()
                && label
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        });
    local_ok && domain_ok
}

/// Raw HTML at `s` (section 6.6): an open or closing tag, a comment, a
/// processing instruction, a declaration or a CDATA section.
fn raw_html(s: &[u8]) -> Option<usize> {
    let find = |from: usize, needle: &[u8]| {
        s.get(from..)?
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|at| from + at + needle.len())
    };
    if s.starts_with(b"<!-->") {
        return Some(5);
    }
    if s.starts_with(b"<!--->") {
        return Some(6);
    }
    if s.starts_with(b"<!--") {
        return find(4, b"-->");
    }
    if s.starts_with(b"<?") {
        return find(2, b"?>");
    }
    if s.starts_with(b"<![CDATA[") {
        return find(9, b"]]>");
    }
    if s.starts_with(b"<!") && s.get(2).is_some_and(u8::is_ascii_alphabetic) {
        return find(2, b">");
    }
    open_tag(s).or_else(|| closing_tag(s))
}
