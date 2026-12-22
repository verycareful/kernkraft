// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Phase 2: inlines (CommonMark 0.31.2, section 6).
//!
//! The text of each paragraph and heading is read left to right into
//! inline nodes: text, code spans, raw HTML, autolinks and line breaks. Runs
//! of `*` and `_` go on a delimiter stack as text, and become emphasis when
//! the text is read (the specification's appendix, "Phase 2").

use std::collections::HashMap;

use super::entity::{reference, unescape};
use super::refs::normalize_label;
use super::scan::{closing_tag, link_destination, link_label, link_title, open_tag};
use super::unicode::{is_punctuation, is_whitespace};
use super::{Extensions, Kind, Mark, MarkKind, NodeId, Pos, Tree};

/// Replaces the one text child of each paragraph and heading with its
/// inlines.
pub(super) fn parse_inlines(tree: &mut Tree, ext: Extensions) {
    // Inline footnotes add paragraphs while this runs, so the end is read
    // again each time.
    let mut next = 0;
    while next < tree.nodes.len() {
        let id = next;
        next += 1;
        if tree.nodes[id].parent.is_none()
            || !matches!(
                tree.nodes[id].kind,
                Kind::Paragraph | Kind::Heading { .. } | Kind::TableCell
            )
        {
            continue;
        }
        let Some(child) = tree.nodes[id].first_child else {
            continue;
        };
        let Kind::Text(full) = std::mem::replace(&mut tree.nodes[child].kind, Kind::SoftBreak)
        else {
            continue;
        };
        tree.nodes[id].first_child = None;
        tree.nodes[id].last_child = None;
        // Spaces and tabs at the end of the block are not part of it; a
        // heading's at its start neither.
        let text = full.trim_end_matches(['\n', ' ', '\t']);
        let text = if matches!(tree.nodes[id].kind, Kind::Heading { .. }) {
            text.trim_start_matches([' ', '\t'])
        } else {
            text
        };
        let mut base = full.len() - full.trim_start_matches([' ', '\t']).len();
        if !matches!(tree.nodes[id].kind, Kind::Heading { .. }) {
            base = 0;
        }
        // A task list item (GFM 0.29, section 5.3): `[ ]` or `[x]` and a
        // space or tab at the start of the item's first paragraph.
        let mut text = text;
        if ext.tasklist && is_first_in_item(tree, id) {
            let b = text.as_bytes();
            if b.len() >= 4
                && b[0] == b'['
                && matches!(b[1], b' ' | b'x' | b'X')
                && b[2] == b']'
                && matches!(b[3], b' ' | b'\t')
            {
                let start = tree.nodes[id].start;
                tree.append(
                    id,
                    Kind::TaskMarker {
                        checked: b[1] != b' ',
                    },
                    start,
                );
                text = &text[3..];
                base += 3;
            }
        }
        let mut parser = Inlines {
            ext,
            tree,
            parent: id,
            text,
            base,
            full: &full,
            pos: 0,
            no_display_end_after: usize::MAX,
            html_ends: [None; 4],
            backtick_runs: None,
            bracket_matches: None,
            line_starts: None,
            pending_text: String::new(),
            delims: Vec::new(),
            last_delim: None,
            brackets: Vec::new(),
            active_links: 0,
        };
        parser.run();
    }
}

/// Whether `id` is the first paragraph of a list item.
fn is_first_in_item(tree: &Tree, id: NodeId) -> bool {
    let Some(parent) = tree.nodes[id].parent else {
        return false;
    };
    matches!(tree.nodes[id].kind, Kind::Paragraph)
        && matches!(tree.nodes[parent].kind, Kind::Item)
        && tree.nodes[parent].first_child == Some(id)
}

struct Inlines<'t, 's> {
    ext: Extensions,
    tree: &'t mut Tree,
    parent: NodeId,
    text: &'s str,
    /// Where `text` starts in `full`, the block's whole text, which maps
    /// an offset to its line and column in the source.
    base: usize,
    full: &'s str,
    pos: usize,
    /// Where each line of the block's text starts, once a position in it is
    /// looked for.
    line_starts: Option<Vec<usize>>,
    /// The `]` that closes each `[`, once an inline footnote is looked for.
    bracket_matches: Option<HashMap<usize, usize>>,
    /// Where each run of backticks starts, by its length, once a code span
    /// is looked for.
    backtick_runs: Option<HashMap<usize, Vec<usize>>>,
    /// A search for the end of display maths from here on finds none.
    no_display_end_after: usize,
    /// For each kind of raw HTML that ends with a fixed text (comment,
    /// processing instruction, CDATA, declaration): where the last search
    /// for that text started and where it found it.
    html_ends: [Option<(usize, Option<usize>)>; 4],
    /// Text read but not yet added as a node.
    pending_text: String,
    /// The delimiter stack, a doubly linked list in a `Vec`.
    delims: Vec<Delim>,
    last_delim: Option<usize>,
    /// Open `[` and `![`, innermost last.
    brackets: Vec<Bracket>,
    /// How many of them are `[` that can still start a link.
    active_links: usize,
}

/// A `[` or `![` that may start a link or an image.
#[derive(Debug, Clone)]
struct Bracket {
    /// The text node holding `[` or `![`.
    node: NodeId,
    image: bool,
    /// A link inside a link is not a link: once a link closes, the openers
    /// before it can no longer start one.
    active: bool,
    /// The last delimiter before the bracket.
    delim_bottom: Option<usize>,
    /// Where the bracket is in the text.
    at: usize,
}

/// A run of `*` or `_` that may open or close emphasis.
#[derive(Debug, Clone)]
struct Delim {
    /// The text node holding the run.
    node: NodeId,
    /// Where the run starts in the text.
    at: usize,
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
    matches!(
        b,
        b'\n'
            | b'\\'
            | b'`'
            | b'&'
            | b'<'
            | b'*'
            | b'_'
            | b'['
            | b']'
            | b'!'
            | b'~'
            | b'^'
            | b'$'
            | b':'
    )
}

impl Inlines<'_, '_> {
    fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    fn rest(&self) -> &str {
        &self.text[self.pos..]
    }

    /// The line and column in the source of byte `at` of the text. A line
    /// after the first is taken to start in the block's first column, which
    /// holds unless a line is lazy or indented further.
    fn source_pos(&mut self, at: usize) -> Pos {
        let at = self.base + at;
        let start = self.tree.nodes[self.parent].start;
        // Where each line of the block starts, found once for the block.
        let full = self.full;
        let lines = self.line_starts.get_or_insert_with(|| {
            std::iter::once(0)
                .chain(
                    full.bytes()
                        .enumerate()
                        .filter(|&(_, b)| b == b'\n')
                        .map(|(i, _)| i + 1),
                )
                .collect()
        });
        let line = lines.partition_point(|&from| from <= at).saturating_sub(1);
        let from = lines.get(line).copied().unwrap_or(0);
        Pos {
            line: start.line + line,
            col: if line == 0 {
                start.col + at
            } else {
                start.col + at - from
            },
        }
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

    /// Notes inline syntax at bytes `from..to` of the text, when the tree
    /// collects it.
    fn mark(&mut self, from: usize, to: usize, kind: MarkKind) {
        let block = self.parent;
        let base = self.base;
        if let Some(marks) = &mut self.tree.marks {
            marks.push(Mark {
                block,
                from: base + from,
                to: base + to,
                kind,
            });
        }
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
                b'~' if self.ext.strikethrough => self.delimiter_run(b),
                b'~' => {
                    self.pending_text.push('~');
                    self.pos += 1;
                }
                b'$' if self.ext.math => self.math(),
                b':' if self.ext.shortcodes && self.shortcode() => {}
                b'$' | b':' => {
                    self.pending_text.push(char::from(b));
                    self.pos += 1;
                }
                b'[' if self.ext.footnotes && self.footnote_reference() => {}
                b'^' if self.ext.footnotes && self.inline_footnote() => {}
                b'^' => {
                    self.pending_text.push('^');
                    self.pos += 1;
                }
                b'[' => self.open_bracket(false, 1),
                b'!' if self.bytes().get(self.pos + 1) == Some(&b'[') => self.open_bracket(true, 2),
                b'!' => {
                    self.pending_text.push('!');
                    self.pos += 1;
                }
                b']' => self.close_bracket(),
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
        let (can_open, can_close) = if ch != b'_' {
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
            at: self.pos - count,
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

    /// `$...$` or `$$...$$`: maths, kept as written, as comrak reads it.
    /// Inline maths may not start or end with a space, and its closing `$`
    /// may not be followed by a digit, so prices stay text; a `$` after a
    /// backslash closes neither. A run of three or more `$` is text.
    fn math(&mut self) {
        let open = self.bytes()[self.pos..]
            .iter()
            .take_while(|&&b| b == b'$')
            .count();
        let after = self.pos + open;
        let close = match open {
            1 => self.inline_math_end(after),
            2 => self.display_math_end(after),
            _ => None,
        };
        match close {
            Some(end) => {
                let literal = self.text[after..end].to_owned();
                self.flush_text();
                self.append(Kind::Math {
                    display: open == 2,
                    literal,
                });
                self.mark(self.pos, end + open, MarkKind::Math);
                self.pos = end + open;
            }
            None => {
                self.pending_text.push_str(&self.text[self.pos..after]);
                self.pos = after;
            }
        }
    }

    /// Where inline maths whose text starts at `from` ends.
    fn inline_math_end(&self, from: usize) -> Option<usize> {
        let bytes = self.bytes();
        if bytes.get(from).is_none_or(u8::is_ascii_whitespace) {
            return None;
        }
        let mut i = from;
        loop {
            let at = i + bytes[i..].iter().position(|&b| b == b'$')?;
            let before = bytes[at - 1];
            if before.is_ascii_whitespace() {
                return None;
            }
            if before == b'\\' {
                i = at + 1;
                continue;
            }
            if bytes.get(at + 1).is_some_and(u8::is_ascii_digit) {
                return None;
            }
            return Some(at);
        }
    }

    /// Where display maths whose text starts at `from` ends. Once a search finds
    /// no end, none from later in the text can, so the text is read once.
    fn display_math_end(&mut self, from: usize) -> Option<usize> {
        if from >= self.no_display_end_after {
            return None;
        }
        let bytes = self.text.as_bytes();
        let mut i = from;
        while let Some(found) = bytes[i..].iter().position(|&b| b == b'$') {
            let at = i + found;
            if bytes[at - 1] != b'\\' && bytes.get(at + 1) == Some(&b'$') {
                return Some(at);
            }
            i = at + 1;
        }
        self.no_display_end_after = from;
        None
    }

    /// `:name:` where the name is a shortcode: its emoji.
    fn shortcode(&mut self) -> bool {
        let bytes = self.bytes();
        let from = self.pos + 1;
        let len = bytes[from..]
            .iter()
            .take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-'))
            .count();
        if len == 0 || bytes.get(from + len) != Some(&b':') {
            return false;
        }
        let Some(emoji) = super::emoji(&self.text[from..from + len]) else {
            return false;
        };
        self.flush_text();
        self.append(Kind::ShortCode { emoji });
        self.pos = from + len + 1;
        true
    }

    /// `[^label]` where a footnote of that label is defined: a reference to
    /// it.
    fn footnote_reference(&mut self) -> bool {
        let rest = &self.text[self.pos..];
        let Some(inner) = rest.strip_prefix("[^") else {
            return false;
        };
        // A label has no space or `[`, so the search stops at the first.
        let Some(close) = inner.find(|c: char| c == ']' || c == '[' || c.is_whitespace()) else {
            return false;
        };
        let label = &inner[..close];
        if label.is_empty() || !inner[close..].starts_with(']') {
            return false;
        }
        let key = normalize_label(&format!("[{label}]"));
        if !self.tree.footnotes.contains_key(&key) {
            return false;
        }
        self.flush_text();
        self.append(Kind::FootnoteReference { label: key });
        self.pos += 2 + close + 1;
        true
    }

    /// `^[text]`: an inline footnote, whose text becomes a definition of its
    /// own (read as a paragraph like any other) and a reference to it.
    fn inline_footnote(&mut self) -> bool {
        if self.bytes().get(self.pos + 1) != Some(&b'[') {
            return false;
        }
        // The `]` that closes each `[`, nested ones counted and escaped ones
        // not, found once for the block.
        let matches = self.bracket_matches.get_or_insert_with(|| {
            let bytes = self.text.as_bytes();
            let mut matches = HashMap::new();
            let mut open = Vec::new();
            let mut i = 0;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' => i += 1,
                    b'[' => open.push(i),
                    b']' => {
                        if let Some(at) = open.pop() {
                            matches.insert(at, i);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            matches
        });
        let Some(&end) = matches.get(&(self.pos + 1)) else {
            return false;
        };
        let inner = self.text[self.pos + 2..end].to_owned();
        if inner.trim().is_empty() {
            return false;
        }
        self.tree.inline_footnotes += 1;
        let label = format!("__inline_{}", self.tree.inline_footnotes);
        // The note spans `^[` to `]`; its paragraph is what is inside.
        let (open, close) = (self.source_pos(self.pos), self.source_pos(end));
        let def = self.tree.append(
            super::ROOT,
            Kind::FootnoteDefinition {
                label: label.clone(),
            },
            open,
        );
        self.tree.nodes[def].end = close;
        let text_start = self.source_pos(self.pos + 2);
        let para = self.tree.append(def, Kind::Paragraph, text_start);
        // The text ends on the byte before `]`, whatever character it is in.
        self.tree.nodes[para].end = Pos {
            line: close.line,
            col: close.col.saturating_sub(1),
        };
        self.tree.append(para, Kind::Text(inner), open);
        let key = normalize_label(&format!("[{label}]"));
        self.tree.footnotes.insert(key.clone(), def);
        self.flush_text();
        self.append(Kind::FootnoteReference { label: key });
        self.pos = end + 1;
        true
    }

    fn open_bracket(&mut self, image: bool, len: usize) {
        self.flush_text();
        let text = self.text[self.pos..self.pos + len].to_owned();
        let node = self.append(Kind::Text(text));
        if !image {
            self.active_links += 1;
        }
        self.brackets.push(Bracket {
            node,
            image,
            active: true,
            delim_bottom: self.last_delim,
            at: self.pos,
        });
        self.pos += len;
    }

    /// `]` (section 6.3, 6.4): with the innermost open bracket, an inline
    /// link (`(destination "title")`), a full reference (`[label]`), a
    /// collapsed one (`[]`) or a shortcut (the text itself as the label)
    /// makes a link or an image; otherwise the brackets are text.
    fn close_bracket(&mut self) {
        let close_at = self.pos;
        self.pos += 1;
        let Some(opener) = self.brackets.pop() else {
            self.pending_text.push(']');
            return;
        };
        if !opener.image && opener.active {
            self.active_links -= 1;
        }
        if !opener.active {
            self.pending_text.push(']');
            return;
        }
        let Some((url, title, end)) = self.link_target(&opener, close_at) else {
            self.pending_text.push(']');
            return;
        };
        self.flush_text();
        self.pos = end;
        let kind = if opener.image {
            Kind::Image { url, title }
        } else {
            Kind::Link { url, title }
        };
        let link = self.tree.insert_after(opener.node, kind);
        let mark = if opener.image {
            MarkKind::Image
        } else {
            MarkKind::Link
        };
        self.mark(opener.at, end, mark);
        // A link or image knows its own place in the source, for the
        // problems found in it.
        self.tree.nodes[link].start = self.source_pos(opener.at);
        self.tree.nodes[link].end = self.source_pos(end - 1);
        self.tree.move_siblings_into(link, None, link);
        self.process_emphasis(opener.delim_bottom);
        self.tree.unlink(opener.node);
        if !opener.image {
            // From the innermost out, until no active `[` is left: images
            // between them are passed once, not again for every link.
            for earlier in self.brackets.iter_mut().rev() {
                if self.active_links == 0 {
                    break;
                }
                if !earlier.image && earlier.active {
                    earlier.active = false;
                    self.active_links -= 1;
                }
            }
        }
    }

    /// What follows `]` at `close_at`: the destination, the title and where
    /// the link ends, or `None` when it is no link.
    fn link_target(&self, opener: &Bracket, close_at: usize) -> Option<(String, String, usize)> {
        let bytes = self.bytes();
        let after = close_at + 1;
        if bytes.get(after) == Some(&b'(') {
            if let Some(found) = inline_target(&bytes[after..]) {
                let (len, dest, title) = found;
                return Some((unescape(&dest), unescape(&title), after + len));
            }
        }
        // A reference: `[label]`, `[]`, or the link text alone.
        let text_from = opener.at + if opener.image { 1 } else { 0 };
        let own_label = &self.text[text_from..=close_at];
        let (label, end) = match link_label(&bytes[after..]) {
            Some(len) => (&self.text[after..after + len], after + len),
            None if bytes[after..].starts_with(b"[]") => (own_label, after + 2),
            None => (own_label, after),
        };
        link_label(label.as_bytes()).filter(|&len| len == label.len())?;
        let def = self.tree.refs.get(&normalize_label(label))?;
        Some((unescape(&def.url), unescape(&def.title), end))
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
                let pairs = if d.ch == b'~' {
                    // Strikethrough: one or two tildes, the same on each side.
                    od.count == d.count && d.count <= 2
                } else {
                    !((od.can_close || d.can_open)
                        && (od.orig + d.orig).is_multiple_of(3)
                        && !(od.orig.is_multiple_of(3) && d.orig.is_multiple_of(3)))
                };
                if od.ch == d.ch && od.can_open && pairs {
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
            let used = if d.ch == b'~' {
                d.count
            } else if self.delims[o].count >= 2 && d.count >= 2 {
                2
            } else {
                1
            };
            self.delims[o].count -= used;
            self.delims[c].count -= used;
            // The opener gives its innermost delimiters, the closer its
            // outermost: the emphasis runs from one to the other.
            let from = self.delims[o].at + self.delims[o].count;
            let to = d.at + (d.orig - d.count) + used;
            let (open_node, close_node) = (self.delims[o].node, d.node);
            self.set_run(open_node, self.delims[o].count, d.ch);
            self.set_run(close_node, self.delims[c].count, d.ch);
            let kind = match (d.ch, used) {
                (b'~', _) => Kind::Strikethrough,
                (_, 2) => Kind::Strong,
                _ => Kind::Emph,
            };
            let mark = match kind {
                Kind::Strikethrough => MarkKind::Strikethrough,
                Kind::Strong => MarkKind::Strong,
                _ => MarkKind::Emph,
            };
            self.mark(from, to, mark);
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
        // Where every run of backticks starts, by length, found once for the
        // block: the closing run is the first of the same length after.
        let runs = self.backtick_runs.get_or_insert_with(|| {
            let mut runs: HashMap<usize, Vec<usize>> = HashMap::new();
            let bytes = self.text.as_bytes();
            let mut i = 0;
            while let Some(at) = bytes[i..].iter().position(|&b| b == b'`') {
                let start = i + at;
                let len = bytes[start..].iter().take_while(|&&b| b == b'`').count();
                runs.entry(len).or_default().push(start);
                i = start + len;
            }
            runs
        });
        let close = runs.get(&open).and_then(|starts| {
            let next = starts.partition_point(|&start| start < after);
            starts.get(next).copied()
        });
        if let Some(i) = close {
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
            self.mark(self.pos, i + open, MarkKind::Code);
            self.pos = i + open;
            return;
        }
        // No closing run: the backticks are text.
        self.pending_text.push_str(&self.text[self.pos..after]);
        self.pos = after;
    }

    /// Raw HTML at the position (section 6.6): its length. A comment,
    /// processing instruction, CDATA section or declaration ends at the
    /// first `-->`, `?>`, `]]>` or `>` after it; where each next one is is
    /// remembered, so a text full of unclosed ones is read once.
    fn raw_html(&mut self) -> Option<usize> {
        let s = &self.bytes()[self.pos..];
        if s.starts_with(b"<!-->") {
            return Some(5);
        }
        if s.starts_with(b"<!--->") {
            return Some(6);
        }
        let (end, from) = if s.starts_with(b"<!--") {
            (0, 4)
        } else if s.starts_with(b"<?") {
            (1, 2)
        } else if s.starts_with(b"<![CDATA[") {
            (2, 9)
        } else if s.starts_with(b"<!") && s.get(2).is_some_and(u8::is_ascii_alphabetic) {
            (3, 2)
        } else {
            return open_tag(s).or_else(|| closing_tag(s));
        };
        let needle: &[u8] = [b"-->".as_slice(), b"?>", b"]]>", b">"][end];
        let from = self.pos + from;
        let found = match self.html_ends[end] {
            // The last search started no later and found nothing, or found
            // an end that is still ahead.
            Some((searched, None)) if searched <= from => None,
            Some((searched, Some(at))) if searched <= from && from <= at => Some(at),
            _ => {
                let at = self.bytes()[from..]
                    .windows(needle.len())
                    .position(|w| w == needle)
                    .map(|at| from + at);
                self.html_ends[end] = Some((from, at));
                at
            }
        };
        found.map(|at| at + needle.len() - self.pos)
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
            self.mark(self.pos, self.pos + len, MarkKind::Url);
            self.pos += len;
            return;
        }
        if let Some(len) = self.raw_html() {
            let html = self.text[self.pos..self.pos + len].to_owned();
            self.flush_text();
            let id = self.append(Kind::HtmlInline(html));
            // Its own place, so an image tag in it is reported on its line.
            self.tree.nodes[id].start = self.source_pos(self.pos);
            self.tree.nodes[id].end = self.source_pos(self.pos + len - 1);
            self.mark(self.pos, self.pos + len, MarkKind::Html);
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
    // Neither form holds `<`, a space or a control character, so the search
    // for `>` stops at the first of them.
    let end = s
        .iter()
        .skip(1)
        .position(|&b| b == b'>' || b == b'<' || b <= b' ')
        .map(|at| at + 1)?;
    if s[end] != b'>' {
        return None;
    }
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

/// An inline link's target at `s`, which starts with `(` (section 6.3):
/// whitespace, an optional destination, whitespace, an optional title
/// after whitespace, whitespace, `)`. Returns the length, the destination
/// and the title as written.
fn inline_target(s: &[u8]) -> Option<(usize, String, String)> {
    let ws = |i: usize| {
        s[i..]
            .iter()
            .take_while(|&&b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
            .count()
    };
    let mut i = 1;
    i += ws(i);
    if s.get(i) == Some(&b')') {
        return Some((i + 1, String::new(), String::new()));
    }
    let mut dest = String::new();
    if let Some((len, d)) = link_destination(&s[i..]) {
        dest = String::from_utf8_lossy(d).into_owned();
        i += len;
    }
    let gap = ws(i);
    i += gap;
    let mut title = String::new();
    if gap > 0 {
        if let Some((len, t)) = link_title(&s[i..]) {
            title = String::from_utf8_lossy(t).into_owned();
            i += len;
            i += ws(i);
        }
    }
    (s.get(i) == Some(&b')')).then(|| (i + 1, dest, title))
}
