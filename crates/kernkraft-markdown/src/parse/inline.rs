// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Phase 2: inlines (CommonMark 0.31.2, section 6).
//!
//! The text of each paragraph and heading is read left to right into
//! inline nodes: text, code spans, raw HTML, autolinks and line breaks. Runs
//! of `*` and `_` go on a delimiter stack as text, and become emphasis when
//! the text is read (the specification's appendix, "Phase 2").

use super::entity::reference;
use super::scan::{closing_tag, open_tag};
use super::unicode::{is_punctuation, is_whitespace};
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
            delims: Vec::new(),
            last_delim: None,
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
    /// The delimiter stack, a doubly linked list in a `Vec`.
    delims: Vec<Delim>,
    last_delim: Option<usize>,
}

/// A run of `*` or `_` that may open or close emphasis.
#[derive(Debug, Clone)]
struct Delim {
    /// The text node holding the run.
    node: NodeId,
    ch: u8,
    /// Delimiters left in the run, and the run's length as read.
    count: usize,
    orig: usize,
    can_open: bool,
    can_close: bool,
    prev: Option<usize>,
    next: Option<usize>,
}

/// The bytes that may start something other than text.
fn is_special(b: u8) -> bool {
    matches!(b, b'\n' | b'\\' | b'`' | b'&' | b'<' | b'*' | b'_')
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
                b'*' | b'_' => self.delimiter_run(b),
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
        self.process_emphasis(None);
    }

    /// A run of `*` or `_` (section 6.2): whether it can open or close
    /// emphasis depends on what is on each side of it.
    fn delimiter_run(&mut self, ch: u8) {
        let count = self.bytes()[self.pos..]
            .iter()
            .take_while(|&&b| b == ch)
            .count();
        let before = self.text[..self.pos].chars().next_back().unwrap_or('\n');
        let after = self.text[self.pos + count..].chars().next().unwrap_or('\n');
        let left_flanking = !is_whitespace(after)
            && (!is_punctuation(after) || is_whitespace(before) || is_punctuation(before));
        let right_flanking = !is_whitespace(before)
            && (!is_punctuation(before) || is_whitespace(after) || is_punctuation(after));
        let (can_open, can_close) = if ch == b'*' {
            (left_flanking, right_flanking)
        } else {
            (
                left_flanking && (!right_flanking || is_punctuation(before)),
                right_flanking && (!left_flanking || is_punctuation(after)),
            )
        };
        self.flush_text();
        let run = self.text[self.pos..self.pos + count].to_owned();
        let node = self.append(Kind::Text(run));
        self.pos += count;
        let id = self.delims.len();
        self.delims.push(Delim {
            node,
            ch,
            count,
            orig: count,
            can_open,
            can_close,
            prev: self.last_delim,
            next: None,
        });
        if let Some(last) = self.last_delim {
            self.delims[last].next = Some(id);
        }
        self.last_delim = Some(id);
    }

    fn remove_delim(&mut self, id: usize) {
        let (prev, next) = (self.delims[id].prev, self.delims[id].next);
        if let Some(p) = prev {
            self.delims[p].next = next;
        }
        match next {
            Some(n) => self.delims[n].prev = prev,
            None => self.last_delim = prev,
        }
    }

    /// The delimiter after `bottom` (the first of all when `bottom` is
    /// `None`).
    fn first_above(&self, bottom: Option<usize>) -> Option<usize> {
        let mut cur = self.last_delim;
        let mut first = None;
        while let Some(id) = cur {
            if Some(id) == bottom {
                break;
            }
            first = Some(id);
            cur = self.delims[id].prev;
        }
        first
    }

    /// Matches closers with openers above `bottom`, from the first closer
    /// on, and turns each pair into emphasis or strong emphasis (the
    /// specification's "process emphasis" procedure, rules 9 and 10 of
    /// section 6.2 included).
    fn process_emphasis(&mut self, bottom: Option<usize>) {
        // The lowest opener worth looking at again, by delimiter, closer
        // length modulo 3 and whether the closer can also open.
        let mut openers_bottom = [bottom; 12];
        let mut closer = self.first_above(bottom);
        while let Some(c) = closer {
            let d = self.delims[c].clone();
            if !d.can_close {
                closer = d.next;
                continue;
            }
            let key = usize::from(d.ch == b'_') * 6 + (d.orig % 3) * 2 + usize::from(d.can_open);
            let mut opener = d.prev;
            let mut found = None;
            while let Some(o) = opener {
                if Some(o) == bottom || Some(o) == openers_bottom[key] {
                    break;
                }
                let od = &self.delims[o];
                let odd_match = (od.can_close || d.can_open)
                    && (od.orig + d.orig).is_multiple_of(3)
                    && !(od.orig.is_multiple_of(3) && d.orig.is_multiple_of(3));
                if od.ch == d.ch && od.can_open && !odd_match {
                    found = Some(o);
                    break;
                }
                opener = od.prev;
            }
            let Some(o) = found else {
                openers_bottom[key] = d.prev;
                let next = d.next;
                if !d.can_open {
                    self.remove_delim(c);
                }
                closer = next;
                continue;
            };
            let used = if self.delims[o].count >= 2 && d.count >= 2 {
                2
            } else {
                1
            };
            self.delims[o].count -= used;
            self.delims[c].count -= used;
            let (open_node, close_node) = (self.delims[o].node, d.node);
            self.set_run(open_node, self.delims[o].count, d.ch);
            self.set_run(close_node, self.delims[c].count, d.ch);
            let kind = if used == 2 { Kind::Strong } else { Kind::Emph };
            let emph = self.tree.insert_after(open_node, kind);
            self.tree.move_siblings_into(emph, Some(close_node), emph);
            // The delimiters between the two are text now.
            let mut between = self.delims[o].next;
            while let Some(b) = between {
                if b == c {
                    break;
                }
                between = self.delims[b].next;
                self.remove_delim(b);
            }
            if self.delims[o].count == 0 {
                self.tree.unlink(open_node);
                self.remove_delim(o);
            }
            if self.delims[c].count == 0 {
                let next = self.delims[c].next;
                self.tree.unlink(close_node);
                self.remove_delim(c);
                closer = next;
            }
        }
        // Whatever is left above `bottom` is text.
        while let Some(last) = self.last_delim {
            if Some(last) == bottom {
                break;
            }
            self.remove_delim(last);
        }
    }

    fn set_run(&mut self, node: NodeId, count: usize, ch: u8) {
        self.tree.nodes[node].kind = Kind::Text(char::from(ch).to_string().repeat(count));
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
