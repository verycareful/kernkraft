// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Phase 1: the block structure (CommonMark 0.31.2, sections 2 to 5 and
//! appendix "Phase 1: block structure").
//!
//! Each line is matched against the open blocks from the document down; what
//! is left either starts new blocks or is added to the deepest open one as
//! text. Tabs are expanded to the next multiple of four columns only where
//! indentation is measured (section 2.2), and a tab may be consumed in part.

use super::entity::unescape;
use super::gfm::{delimiter_row, split_row, Cell};
use super::refs::normalize_label;
use super::refs::take_definitions;
use super::scan::{html_block_end, html_block_start};
use super::{AlertKind, Extensions, Kind, NodeId, Pos, Tree, ROOT};

/// Columns from one tab stop to the next (CommonMark 0.31.2, section 2.2).
const TAB_STOP: usize = 4;
/// Columns of indentation that make a line indented code (section 4.4).
const CODE_INDENT: usize = 4;

/// Parse-time state of a block, beside its node.
#[derive(Debug, Clone, Default)]
struct State {
    open: bool,
    /// The lines of a paragraph or code block, each ending in `\n`.
    content: String,
    fence_char: u8,
    fence_len: usize,
    fence_offset: usize,
    last_line_blank: bool,
    /// A list item's marker column and the width of marker and padding.
    marker_offset: usize,
    padding: usize,
    /// The last line of an indented code block that is not blank, and its
    /// length, for the block's end.
    last_code_line: (usize, usize),
    /// An HTML block's kind, 1 to 7 (section 4.6).
    html_kind: u8,
    /// The end was set on the block's closing line (a fence, the end of an
    /// HTML block).
    end_set: bool,
}

struct Parser<'s> {
    ext: Extensions,
    tree: Tree,
    state: Vec<State>,
    /// The deepest open block.
    tip: NodeId,
    line_number: usize,
    line: &'s str,
    offset: usize,
    column: usize,
    first_nonspace: usize,
    first_nonspace_column: usize,
    indent: usize,
    blank: bool,
    partially_consumed_tab: bool,
    /// The length of the previous line, without its line ending.
    last_line_length: usize,
    /// The deepest open block before this line.
    old_tip: NodeId,
    /// The deepest block this line continues.
    last_matched: NodeId,
    /// The blocks this line does not continue are closed.
    unmatched_closed: bool,
}

/// Parses the block structure of `source`; paragraph and heading text is left
/// as one [`Kind::Text`] child each, for the inline phase.
pub(super) fn parse_blocks(source: &str, ext: Extensions) -> Tree {
    let mut parser = Parser {
        ext,
        tree: Tree::new(),
        state: vec![State {
            open: true,
            ..State::default()
        }],
        tip: ROOT,
        line_number: 0,
        line: "",
        offset: 0,
        column: 0,
        first_nonspace: 0,
        first_nonspace_column: 0,
        indent: 0,
        blank: false,
        partially_consumed_tab: false,
        last_line_length: 0,
        old_tip: ROOT,
        last_matched: ROOT,
        unmatched_closed: true,
    };
    // Section 2.3: U+0000 is replaced by U+FFFD.
    let cleaned;
    let source = if source.contains('\0') {
        cleaned = source.replace('\0', "\u{FFFD}");
        cleaned.as_str()
    } else {
        source
    };
    for line in lines(source) {
        parser.process_line(line);
    }
    parser.finish()
}

/// The lines of `source`, each without its line ending (`\n`, `\r\n` or
/// `\r`). A final line ending does not start another line.
fn lines(source: &str) -> impl Iterator<Item = &str> {
    let bytes = source.as_bytes();
    let mut start = 0;
    std::iter::from_fn(move || {
        if start >= bytes.len() {
            return None;
        }
        let mut i = start;
        while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
            i += 1;
        }
        let line = &source[start..i];
        if i < bytes.len() && bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            i += 1;
        }
        start = i + 1;
        Some(line)
    })
}

fn is_space_or_tab(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

impl<'s> Parser<'s> {
    fn byte(&self, i: usize) -> Option<u8> {
        self.line.as_bytes().get(i).copied()
    }

    fn kind(&self, id: NodeId) -> &Kind {
        &self.tree.nodes[id].kind
    }

    fn add_child(&mut self, parent: NodeId, kind: Kind, col: usize) -> NodeId {
        self.close_unmatched();
        // A block that cannot hold this one is closed, up to one that can.
        let mut parent = parent;
        while !can_contain(self.kind(parent), &kind) {
            parent = self.finalize(parent);
        }
        let start = Pos {
            line: self.line_number,
            col,
        };
        let id = self.tree.append(parent, kind, start);
        self.state.push(State {
            open: true,
            ..State::default()
        });
        self.tip = id;
        id
    }

    fn find_first_nonspace(&mut self) {
        // Still ahead of the offset: the spaces before it were counted for
        // an earlier container on this line, as cmark keeps them.
        if self.first_nonspace > self.offset {
            self.indent = self.first_nonspace_column - self.column;
            self.blank = self.first_nonspace >= self.line.len();
            return;
        }
        let mut i = self.offset;
        let mut col = self.column;
        let mut chars_to_tab = TAB_STOP - (col % TAB_STOP);
        while let Some(b) = self.byte(i) {
            match b {
                b' ' => {
                    i += 1;
                    col += 1;
                    chars_to_tab -= 1;
                    if chars_to_tab == 0 {
                        chars_to_tab = TAB_STOP;
                    }
                }
                b'\t' => {
                    i += 1;
                    col += chars_to_tab;
                    chars_to_tab = TAB_STOP;
                }
                _ => break,
            }
        }
        self.first_nonspace = i;
        self.first_nonspace_column = col;
        self.indent = col - self.column;
        self.blank = i >= self.line.len();
    }

    /// Moves past `count` characters, or `count` columns when `columns` is
    /// set (then a tab may be consumed in part).
    fn advance_offset(&mut self, mut count: usize, columns: bool) {
        while count > 0 {
            let Some(b) = self.byte(self.offset) else {
                break;
            };
            if b == b'\t' {
                let chars_to_tab = TAB_STOP - (self.column % TAB_STOP);
                if columns {
                    self.partially_consumed_tab = chars_to_tab > count;
                    let advance = chars_to_tab.min(count);
                    self.column += advance;
                    if !self.partially_consumed_tab {
                        self.offset += 1;
                    }
                    count -= advance;
                } else {
                    self.partially_consumed_tab = false;
                    self.column += chars_to_tab;
                    self.offset += 1;
                    count -= 1;
                }
            } else {
                self.partially_consumed_tab = false;
                self.offset += 1;
                self.column += 1;
                count -= 1;
            }
        }
    }

    fn process_line(&mut self, line: &'s str) {
        self.line = line;
        self.line_number += 1;
        self.offset = 0;
        self.column = 0;
        self.first_nonspace = 0;
        self.first_nonspace_column = 0;
        self.blank = false;
        self.partially_consumed_tab = false;
        self.old_tip = self.tip;
        self.unmatched_closed = false;

        // Step 1: which open blocks does this line continue?
        let mut container = ROOT;
        let mut all_matched = true;
        while let Some(last) = self.tree.nodes[container].last_child {
            if !self.state[last].open {
                break;
            }
            container = last;
            self.find_first_nonspace();
            match self.continues(container) {
                Continue::Yes => {}
                Continue::No => {
                    container = self.tree.nodes[container].parent.unwrap_or(ROOT);
                    all_matched = false;
                    break;
                }
                Continue::LineDone => {
                    self.last_line_length = line.len();
                    return;
                }
            }
        }
        let last_matched = container;
        self.last_matched = container;

        // Step 2: new blocks start. A container block (quote, list item)
        // goes on looking inside itself; a leaf block ends the search.
        let maybe_lazy = matches!(self.kind(self.tip), Kind::Paragraph);
        let mut leaf_started = false;
        while !matches!(
            self.kind(container),
            Kind::CodeBlock { .. } | Kind::HtmlBlock { .. }
        ) {
            self.find_first_nonspace();
            let indented = self.indent >= CODE_INDENT;
            if !indented && self.byte(self.first_nonspace) == Some(b'>') {
                let col = self.first_nonspace + 1;
                self.advance_offset(self.indent + 1, true);
                if self.byte(self.offset).is_some_and(is_space_or_tab) {
                    self.advance_offset(1, true);
                }
                container = self.add_child(container, Kind::BlockQuote, col);
                if self.ext.alerts && self.try_alert(container) {
                    leaf_started = true;
                    break;
                }
            } else if !indented
                && self.ext.footnotes
                && self.try_footnote_definition(&mut container)
            {
                // Goes on: the definition holds blocks.
            } else if !indented && self.try_atx_heading(&mut container)
                || !indented && self.try_fenced_code(&mut container)
                || !indented
                    && matches!(self.kind(container), Kind::Paragraph)
                    && self.try_setext_heading(container)
                || !indented
                    && self.ext.table
                    && matches!(self.kind(container), Kind::Paragraph)
                    && self.try_table(&mut container)
                || !indented && self.try_thematic_break(&mut container)
            {
                leaf_started = true;
                break;
            } else if let Some(html_kind) = (!indented)
                .then(|| {
                    let interrupts = matches!(self.kind(container), Kind::Paragraph);
                    html_block_start(&self.line.as_bytes()[self.first_nonspace..], interrupts)
                })
                .flatten()
            {
                // The line, indentation and all, is the block's first line.
                let col = self.first_nonspace + 1;
                container = self.add_child(
                    container,
                    Kind::HtmlBlock {
                        literal: String::new(),
                    },
                    col,
                );
                self.state[container].html_kind = html_kind;
                break;
            } else if !indented && self.try_list_item(&mut container) {
                // Goes on: the item may start with another block.
            } else if indented && !maybe_lazy && !self.blank {
                self.advance_offset(CODE_INDENT, true);
                let col = self.offset + 1;
                container = self.add_child(
                    container,
                    Kind::CodeBlock {
                        fenced: false,
                        info: String::new(),
                        literal: String::new(),
                    },
                    col,
                );
                break;
            } else {
                break;
            }
        }

        // Step 3: the rest of the line is text.
        if leaf_started {
            // A heading, fence or break uses its whole line.
            self.last_line_length = line.len();
            return;
        }
        self.find_first_nonspace();
        if self.blank {
            if let Some(last) = self.tree.nodes[container].last_child {
                self.state[last].last_line_blank = true;
            }
        }
        // A blank line counts against a list's tightness, except in a quote
        // (whose lines start with `>`), a fenced code block, or an item that
        // starts on this line with nothing in it yet.
        let last_line_blank = self.blank
            && match self.kind(container) {
                Kind::BlockQuote
                | Kind::Alert { .. }
                | Kind::Heading { .. }
                | Kind::ThematicBreak => false,
                Kind::CodeBlock { fenced, .. } => !fenced,
                Kind::Item => {
                    !(self.tree.nodes[container].first_child.is_none()
                        && self.tree.nodes[container].start.line == self.line_number)
                }
                _ => true,
            };
        self.state[container].last_line_blank = last_line_blank;
        let mut up = self.tree.nodes[container].parent;
        while let Some(p) = up {
            self.state[p].last_line_blank = false;
            up = self.tree.nodes[p].parent;
        }

        let tip_is_paragraph = matches!(self.kind(self.tip), Kind::Paragraph);
        if !all_matched && !self.blank && tip_is_paragraph && container == last_matched {
            // A lazy continuation line of the open paragraph.
            let tip = self.tip;
            self.add_line(tip);
        } else {
            self.close_unmatched();
            match self.kind(container) {
                Kind::CodeBlock { .. } => self.add_line(container),
                Kind::HtmlBlock { .. } => {
                    let from = self.offset.min(line.len());
                    let kind = self.state[container].html_kind;
                    self.add_line(container);
                    if html_block_end(kind, &line.as_bytes()[from..]) {
                        self.tree.nodes[container].end = Pos {
                            line: self.line_number,
                            col: line.len(),
                        };
                        self.state[container].end_set = true;
                        self.finalize(container);
                        container = self.tree.nodes[container].parent.unwrap_or(ROOT);
                    }
                }
                Kind::Heading { .. } | Kind::ThematicBreak => {}
                _ if self.blank => {}
                Kind::Paragraph => self.add_line(container),
                Kind::Table { .. } => self.add_table_row(container),
                _ => {
                    let col = self.first_nonspace + 1;
                    self.advance_to_first_nonspace();
                    let para = self.add_child(container, Kind::Paragraph, col);
                    self.add_line(para);
                }
            }
            self.tip = container;
            if !matches!(
                self.kind(container),
                Kind::CodeBlock { .. } | Kind::Paragraph
            ) {
                // The deepest open block is the last open one below.
                while let Some(last) = self.tree.nodes[self.tip].last_child {
                    if !self.state[last].open {
                        break;
                    }
                    self.tip = last;
                }
            }
        }
        self.last_line_length = line.len();
    }

    /// Closes the blocks that were open before this line, from the deepest
    /// up to the deepest one this line continues; once per line.
    fn close_unmatched(&mut self) {
        if self.unmatched_closed {
            return;
        }
        self.unmatched_closed = true;
        let mut id = self.old_tip;
        while id != self.last_matched {
            let parent = self.tree.nodes[id].parent.unwrap_or(ROOT);
            self.finalize(id);
            if id == ROOT {
                break;
            }
            id = parent;
        }
    }

    fn advance_to_first_nonspace(&mut self) {
        let cols = self.first_nonspace_column - self.column;
        self.advance_offset(cols, true);
    }

    fn continues(&mut self, id: NodeId) -> Continue {
        match self.kind(id).clone() {
            Kind::CodeBlock { fenced: true, .. } => {
                let fence_char = self.state[id].fence_char;
                let fence_len = self.state[id].fence_len;
                if self.indent < CODE_INDENT {
                    let run = self.run_of(self.first_nonspace, fence_char);
                    if run >= fence_len
                        && self.line.as_bytes()[self.first_nonspace + run..]
                            .iter()
                            .all(|&b| is_space_or_tab(b))
                    {
                        // The closing fence.
                        self.tree.nodes[id].end = Pos {
                            line: self.line_number,
                            col: self.line.len(),
                        };
                        self.state[id].end_set = true;
                        self.close(id);
                        return Continue::LineDone;
                    }
                }
                // Up to the fence's own indentation is removed.
                let mut skip = self.state[id].fence_offset;
                while skip > 0 && self.byte(self.offset).is_some_and(is_space_or_tab) {
                    self.advance_offset(1, true);
                    skip -= 1;
                }
                Continue::Yes
            }
            Kind::CodeBlock { fenced: false, .. } => {
                if self.indent >= CODE_INDENT {
                    self.advance_offset(CODE_INDENT, true);
                    Continue::Yes
                } else if self.blank {
                    self.advance_to_first_nonspace();
                    Continue::Yes
                } else {
                    Continue::No
                }
            }
            Kind::HtmlBlock { .. } => {
                if self.blank && self.state[id].html_kind >= 6 {
                    Continue::No
                } else {
                    Continue::Yes
                }
            }
            Kind::BlockQuote | Kind::Alert { .. } => {
                if self.indent < CODE_INDENT && self.byte(self.first_nonspace) == Some(b'>') {
                    self.advance_offset(self.indent + 1, true);
                    if self.byte(self.offset).is_some_and(is_space_or_tab) {
                        self.advance_offset(1, true);
                    }
                    Continue::Yes
                } else {
                    Continue::No
                }
            }
            Kind::FootnoteDefinition { .. } => {
                if self.indent >= CODE_INDENT {
                    self.advance_offset(CODE_INDENT, true);
                    Continue::Yes
                } else if self.blank && self.tree.nodes[id].first_child.is_some() {
                    self.advance_to_first_nonspace();
                    Continue::Yes
                } else {
                    Continue::No
                }
            }
            Kind::Item => {
                let width = self.state[id].marker_offset + self.state[id].padding;
                if self.indent >= width {
                    self.advance_offset(width, true);
                    Continue::Yes
                } else if self.blank && self.tree.nodes[id].first_child.is_some() {
                    self.advance_to_first_nonspace();
                    Continue::Yes
                } else {
                    Continue::No
                }
            }
            Kind::Heading { .. } | Kind::ThematicBreak => Continue::No,
            Kind::Table { .. } => {
                if self.blank {
                    Continue::No
                } else {
                    Continue::Yes
                }
            }
            Kind::Paragraph => {
                if self.blank {
                    Continue::No
                } else {
                    Continue::Yes
                }
            }
            _ => Continue::Yes,
        }
    }

    /// The length of the run of `c` starting at byte `i`.
    fn run_of(&self, i: usize, c: u8) -> usize {
        self.line.as_bytes()[i.min(self.line.len())..]
            .iter()
            .take_while(|&&b| b == c)
            .count()
    }

    fn try_atx_heading(&mut self, container: &mut NodeId) -> bool {
        let start = self.first_nonspace;
        let level = self.run_of(start, b'#');
        if !(1..=6).contains(&level) {
            return false;
        }
        let after = start + level;
        if after < self.line.len() && !is_space_or_tab(self.line.as_bytes()[after]) {
            return false;
        }
        let col = start + 1;
        let text = atx_content(&self.line[after..]).to_owned();
        let id = self.add_child(
            *container,
            Kind::Heading {
                level: u8::try_from(level).unwrap_or(6),
                setext: false,
            },
            col,
        );
        self.tree.nodes[id].end = Pos {
            line: self.line_number,
            col: self.line.len(),
        };
        self.state[id].content = text;
        self.offset = self.line.len();
        *container = id;
        true
    }

    fn try_fenced_code(&mut self, container: &mut NodeId) -> bool {
        let start = self.first_nonspace;
        let Some(c @ (b'`' | b'~')) = self.byte(start) else {
            return false;
        };
        let len = self.run_of(start, c);
        if len < 3 {
            return false;
        }
        let info = self.line[start + len..].trim_matches(|ch| ch == ' ' || ch == '\t');
        if c == b'`' && info.contains('`') {
            return false;
        }
        let info = unescape(info);
        let col = start + 1;
        let id = self.add_child(
            *container,
            Kind::CodeBlock {
                fenced: true,
                info,
                literal: String::new(),
            },
            col,
        );
        self.state[id].fence_char = c;
        self.state[id].fence_len = len;
        self.state[id].fence_offset = self.indent;
        self.offset = self.line.len();
        *container = id;
        true
    }

    fn try_setext_heading(&mut self, container: NodeId) -> bool {
        let start = self.first_nonspace;
        let Some(c @ (b'=' | b'-')) = self.byte(start) else {
            return false;
        };
        let len = self.run_of(start, c);
        if !self.line.as_bytes()[start + len..]
            .iter()
            .all(|&b| is_space_or_tab(b))
        {
            return false;
        }
        // Definitions at the start of the paragraph are taken first; if
        // nothing else is left, this line is no underline.
        let content = std::mem::take(&mut self.state[container].content);
        let used = take_definitions(&content, &mut self.tree.refs);
        let rest = content[used..].to_owned();
        self.tree.nodes[container].start.line += content[..used].matches('\n').count();
        let empty = rest.trim().is_empty();
        self.state[container].content = rest;
        if empty {
            return false;
        }
        let level = if c == b'=' { 1 } else { 2 };
        self.tree.nodes[container].kind = Kind::Heading {
            level,
            setext: true,
        };
        self.tree.nodes[container].end = Pos {
            line: self.line_number,
            col: self.line.len(),
        };
        self.offset = self.line.len();
        true
    }

    fn try_thematic_break(&mut self, container: &mut NodeId) -> bool {
        let start = self.first_nonspace;
        let Some(c @ (b'*' | b'-' | b'_')) = self.byte(start) else {
            return false;
        };
        let mut count = 0;
        for &b in &self.line.as_bytes()[start..] {
            if b == c {
                count += 1;
            } else if !is_space_or_tab(b) {
                return false;
            }
        }
        if count < 3 {
            return false;
        }
        let id = self.add_child(*container, Kind::ThematicBreak, start + 1);
        self.tree.nodes[id].end = Pos {
            line: self.line_number,
            col: self.line.len(),
        };
        self.offset = self.line.len();
        *container = id;
        true
    }

    /// A GitHub alert: the first line of a new quote is `[!NOTE]` (or
    /// `TIP`, `IMPORTANT`, `WARNING`, `CAUTION`, in any case), with an
    /// optional title after it, as comrak reads it. The line is the alert's and holds no text.
    fn try_alert(&mut self, quote: NodeId) -> bool {
        let rest = self.line[self.offset.min(self.line.len())..].trim_matches([' ', '\t']);
        let Some(inner) = rest.strip_prefix("[!") else {
            return false;
        };
        let Some(close) = inner.find(']') else {
            return false;
        };
        let Some(kind) = AlertKind::from_name(&inner[..close]) else {
            return false;
        };
        let title = inner[close + 1..].trim_matches([' ', '\t']);
        self.tree.nodes[quote].kind = Kind::Alert {
            kind,
            title: (!title.is_empty()).then(|| title.to_owned()),
        };
        self.offset = self.line.len();
        true
    }

    /// A footnote definition starts here: `[^label]:` and then the first
    /// line of its text; the lines after it belong to it when indented by
    /// four columns, as GitHub reads them.
    fn try_footnote_definition(&mut self, container: &mut NodeId) -> bool {
        let start = self.first_nonspace;
        let rest = &self.line[start..];
        let Some(inner) = rest.strip_prefix("[^") else {
            return false;
        };
        let Some(close) = inner.find("]:") else {
            return false;
        };
        let label = &inner[..close];
        if label.is_empty() || label.contains(|c: char| c.is_whitespace() || c == '[' || c == ']') {
            return false;
        }
        let label = label.to_owned();
        let col = start + 1;
        let after = start + 2 + close + 2;
        self.advance_offset(after - self.offset, false);
        while self.byte(self.offset).is_some_and(is_space_or_tab) {
            self.advance_offset(1, true);
        }
        let key = normalize_label(&format!("[{label}]"));
        let id = self.add_child(*container, Kind::FootnoteDefinition { label }, col);
        self.tree.footnotes.entry(key).or_insert(id);
        *container = id;
        true
    }

    /// A list item starts here (section 5.2): a bullet (`-`, `+`, `*`) or one
    /// to nine digits and `.` or `)`, then a space, a tab or the end of the
    /// line. Starts a list too unless the item continues the open one.
    fn try_list_item(&mut self, container: &mut NodeId) -> bool {
        let start = self.first_nonspace;
        let interrupts_paragraph = matches!(self.kind(*container), Kind::Paragraph);
        let bytes = self.line.as_bytes();
        let (ordered, number, delim, width) = match bytes.get(start) {
            Some(&c @ (b'-' | b'+' | b'*')) => (false, 0, c, 1),
            Some(c) if c.is_ascii_digit() => {
                let digits = bytes[start..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                if digits > 9 {
                    return false;
                }
                let Some(&d @ (b'.' | b')')) = bytes.get(start + digits) else {
                    return false;
                };
                let number: u32 = self.line[start..start + digits].parse().unwrap_or(0);
                (true, number, d, digits + 1)
            }
            _ => return false,
        };
        let after = start + width;
        if after < bytes.len() && !is_space_or_tab(bytes[after]) {
            return false;
        }
        if interrupts_paragraph {
            // Only a non-empty item, and of an ordered list only one starting
            // at 1, may interrupt a paragraph.
            let rest_blank = bytes[after..].iter().all(|&b| is_space_or_tab(b));
            if rest_blank || (ordered && number != 1) {
                return false;
            }
        }
        let marker_offset = self.indent;
        let item_col = self.first_nonspace + 1;
        self.advance_offset(after - self.offset, false);
        let (saved_offset, saved_column, saved_partial) =
            (self.offset, self.column, self.partially_consumed_tab);
        while self.column - saved_column <= 5 && self.byte(self.offset).is_some_and(is_space_or_tab)
        {
            self.advance_offset(1, true);
        }
        let spaces = self.column - saved_column;
        let padding = if !(1..5).contains(&spaces) || self.offset >= self.line.len() {
            // Too much space (the item starts with indented code), none, or
            // nothing else on the line: one space belongs to the marker.
            self.offset = saved_offset;
            self.column = saved_column;
            self.partially_consumed_tab = saved_partial;
            if spaces > 0 {
                self.advance_offset(1, true);
            }
            width + 1
        } else {
            width + spaces
        };
        let continues_list = match self.kind(*container) {
            Kind::List {
                ordered: o,
                delim: d,
                ..
            } => *o == ordered && *d == delim,
            _ => false,
        };
        if !continues_list {
            *container = self.add_child(
                *container,
                Kind::List {
                    ordered,
                    start: number,
                    delim,
                    tight: true,
                },
                item_col,
            );
        }
        let item = self.add_child(*container, Kind::Item, item_col);
        self.state[item].marker_offset = marker_offset;
        self.state[item].padding = padding;
        *container = item;
        true
    }

    /// A GFM table starts at a delimiter row under a paragraph whose last
    /// line has as many cells: that line is the header row, the lines
    /// before it stay a paragraph (GFM 0.29, section 4.10).
    fn try_table(&mut self, container: &mut NodeId) -> bool {
        let Some(aligns) = delimiter_row(&self.line[self.first_nonspace..]) else {
            return false;
        };
        let para = *container;
        let content = std::mem::take(&mut self.state[para].content);
        let used = take_definitions(&content, &mut self.tree.refs);
        let rest = &content[used..];
        let mut lines: Vec<&str> = rest.lines().collect();
        let Some(header) = lines.pop() else {
            self.state[para].content = content;
            return false;
        };
        let cells = split_row(header);
        if cells.len() != aligns.len() {
            self.state[para].content = content;
            return false;
        }
        let header_line = self.line_number - 1;
        // The header's line lost its indentation with the paragraph; it
        // starts in the paragraph's column.
        let header_base = self.tree.nodes[para].start.col - 1;
        let columns = aligns.len();
        let table = if lines.is_empty() {
            // The paragraph was only the header: it becomes the table.
            self.tree.nodes[para].kind = Kind::Table { aligns };
            self.tree.nodes[para].start.line = header_line;
            para
        } else {
            let mut before = lines.join("\n");
            before.push('\n');
            // The paragraph ends with the line before the header row.
            let last_len = lines.last().map_or(0, |l| l.len());
            let col = self.tree.nodes[para].start.col + last_len - 1;
            self.tree.nodes[para].end = Pos {
                line: header_line - 1,
                col: col.max(1),
            };
            self.state[para].end_set = true;
            self.state[para].content = before;
            self.add_child(para, Kind::Table { aligns }, 1)
        };
        self.tree.nodes[table].start = Pos {
            line: header_line,
            col: self.tree.nodes[table].start.col,
        };
        let row = (header_line, header_base, header_base + header.len());
        self.append_row(table, cells, true, row, columns);
        self.tree.nodes[table].end = Pos {
            line: self.line_number,
            col: self.line.len(),
        };
        self.tip = table;
        self.offset = self.line.len();
        *container = table;
        true
    }

    fn add_table_row(&mut self, table: NodeId) {
        let columns = match self.kind(table) {
            Kind::Table { aligns } => aligns.len(),
            _ => return,
        };
        let cells = split_row(&self.line[self.first_nonspace..]);
        let row = (self.line_number, self.first_nonspace, self.line.len());
        self.append_row(table, cells, false, row, columns);
        self.tip = table;
    }

    /// Adds a row of `columns` cells: extra cells are dropped, missing ones
    /// are empty. `row` is the row's line, the byte its cells are counted
    /// from and where it ends.
    fn append_row(
        &mut self,
        table: NodeId,
        mut cells: Vec<Cell>,
        header: bool,
        (line, base, len): (usize, usize, usize),
        columns: usize,
    ) {
        let start = Pos { line, col: 1 };
        let end = Pos { line, col: len };
        // A missing cell sits after the last one, with nothing in it.
        let after = cells.last().map_or(0, |c| c.to);
        let padding = Cell {
            text: String::new(),
            from: after,
            to: after,
        };
        cells.resize(columns, padding);
        let row = self.tree.append(table, Kind::TableRow { header }, start);
        self.tree.nodes[row].end = end;
        self.state.push(State::default());
        for cell in cells {
            let cell_start = Pos {
                line,
                col: base + cell.from + 1,
            };
            let id = self.tree.append(row, Kind::TableCell, cell_start);
            self.tree.nodes[id].end = Pos {
                line,
                col: base + cell.to,
            };
            self.state.push(State::default());
            self.tree.append(id, Kind::Text(cell.text), cell_start);
            self.state.push(State::default());
        }
    }

    /// Adds the rest of the line to `id`'s content.
    fn add_line(&mut self, id: NodeId) {
        let mut text = String::new();
        if self.partially_consumed_tab {
            self.offset += 1;
            let chars_to_tab = TAB_STOP - (self.column % TAB_STOP);
            text.extend(std::iter::repeat_n(' ', chars_to_tab));
        }
        let from = if matches!(self.kind(id), Kind::Paragraph) {
            // A paragraph's lines lose their leading spaces and tabs.
            text.clear();
            self.first_nonspace.max(self.offset)
        } else {
            self.offset
        };
        text.push_str(&self.line[from.min(self.line.len())..]);
        text.push('\n');
        if !self.blank {
            self.state[id].last_code_line = (self.line_number, self.line.len());
        }
        self.state[id].content.push_str(&text);
        self.tip = id;
    }

    fn close(&mut self, id: NodeId) {
        self.finalize(id);
    }

    /// Closes `id` and returns its parent.
    fn finalize(&mut self, id: NodeId) -> NodeId {
        let parent = self.tree.nodes[id].parent.unwrap_or(ROOT);
        if self.tip == id {
            self.tip = parent;
        }
        if !self.state[id].open {
            return parent;
        }
        self.state[id].open = false;
        self.set_end(id);
        let mut content = std::mem::take(&mut self.state[id].content);
        if matches!(self.kind(id), Kind::Paragraph) {
            // Link reference definitions at the start of a paragraph are not
            // its text; a paragraph of nothing else is no paragraph.
            let used = take_definitions(&content, &mut self.tree.refs);
            if used > 0 {
                self.tree.nodes[id].start.line += content[..used].matches('\n').count();
                content.drain(..used);
                if content.trim().is_empty() {
                    self.tree.remove_last_child(parent);
                    return parent;
                }
            }
        }
        match &mut self.tree.nodes[id].kind {
            Kind::HtmlBlock { literal } => *literal = content,
            Kind::CodeBlock {
                fenced, literal, ..
            } => {
                if *fenced {
                    *literal = content;
                } else {
                    // Trailing blank lines are not part of an indented block.
                    let mut lines: Vec<&str> = content.split_inclusive('\n').collect();
                    while lines.last().is_some_and(|l| {
                        l.trim_matches(|c| c == ' ' || c == '\t' || c == '\n')
                            .is_empty()
                    }) {
                        lines.pop();
                    }
                    *literal = lines.concat();
                }
            }
            Kind::Paragraph | Kind::Heading { .. } => {
                let text = content;
                if !text.is_empty() || matches!(self.kind(id), Kind::Paragraph) {
                    let start = self.tree.nodes[id].start;
                    self.tree.append(id, Kind::Text(text), start);
                    self.state.push(State::default());
                }
            }
            _ => {}
        }
        if matches!(self.kind(id), Kind::List { .. }) {
            let tight = self.list_is_tight(id);
            if let Kind::List { tight: t, .. } = &mut self.tree.nodes[id].kind {
                *t = tight;
            }
        }
        parent
    }

    /// A list is loose if an item but the last ends with a blank line, or
    /// two blocks inside an item are separated by one (section 5.3).
    fn list_is_tight(&self, list: NodeId) -> bool {
        for item in self.tree.children(list) {
            let next_item = self.tree.nodes[item].next.is_some();
            if self.state[item].last_line_blank && next_item {
                return false;
            }
            for sub in self.tree.children(item) {
                let more = next_item || self.tree.nodes[sub].next.is_some();
                if more && self.ends_with_blank_line(sub) {
                    return false;
                }
            }
        }
        true
    }

    fn ends_with_blank_line(&self, id: NodeId) -> bool {
        let mut cur = Some(id);
        while let Some(node) = cur {
            if self.state[node].last_line_blank {
                return true;
            }
            cur = match self.kind(node) {
                Kind::List { .. } | Kind::Item => self.tree.nodes[node].last_child,
                _ => None,
            };
        }
        false
    }

    /// Where a block ends: a heading, break or fenced block that was closed
    /// on its own line keeps the end set then; an indented code block ends
    /// with its last line that is not blank; a container ends with its last
    /// child; anything else at the end of the line before the one that closed
    /// it (or of the last line, at the end of the input).
    fn set_end(&mut self, id: NodeId) {
        let line_before = Pos {
            line: (self.line_number - 1).max(self.tree.nodes[id].start.line),
            col: self.last_line_length,
        };
        let end = match self.kind(id) {
            Kind::Heading { .. } | Kind::ThematicBreak => return,
            Kind::CodeBlock { .. } | Kind::HtmlBlock { .. } if self.state[id].end_set => return,
            Kind::CodeBlock { fenced: false, .. } => {
                let (line, col) = self.state[id].last_code_line;
                Pos { line, col }
            }
            _ if self.state[id].end_set => return,
            Kind::Table { .. } => {
                // The delimiter row, or the last body row.
                let own = self.tree.nodes[id].end;
                match self.tree.nodes[id].last_child {
                    Some(last) if self.tree.nodes[last].end.line > own.line => {
                        self.tree.nodes[last].end
                    }
                    _ => own,
                }
            }
            // A quote ends on the last line that continued it, even when
            // that line holds only `>`, as cmark reports it.
            Kind::BlockQuote | Kind::Alert { .. } => line_before,
            Kind::FootnoteDefinition { .. } | Kind::List { .. } | Kind::Item => {
                match self.tree.nodes[id].last_child {
                    Some(last) => {
                        if self.state[last].open {
                            self.finalize(last);
                        }
                        self.tree.nodes[last].end
                    }
                    None => line_before,
                }
            }
            _ => line_before,
        };
        self.tree.nodes[id].end = end;
    }

    fn finish(mut self) -> Tree {
        // A line past the end closes every block.
        self.line_number += 1;
        while self.tip != ROOT {
            let tip = self.tip;
            self.finalize(tip);
        }
        let mut id = ROOT;
        // Close anything still open (a container with no open tip).
        while let Some(last) = self.tree.nodes[id].last_child {
            if self.state[last].open {
                self.finalize(last);
            }
            id = last;
        }
        let end_line = self.line_number - 1;
        self.tree.nodes[ROOT].end = Pos {
            line: end_line,
            col: self.last_line_length,
        };
        self.tree
    }
}

enum Continue {
    Yes,
    No,
    /// The line was used up (a closing fence).
    LineDone,
}

fn can_contain(parent: &Kind, child: &Kind) -> bool {
    match parent {
        Kind::Document
        | Kind::BlockQuote
        | Kind::Alert { .. }
        | Kind::FootnoteDefinition { .. }
        | Kind::Item => !matches!(
            child,
            Kind::Item | Kind::TableRow { .. } | Kind::TableCell | Kind::Text(_) | Kind::SoftBreak
        ),
        Kind::Table { .. } => matches!(child, Kind::TableRow { .. }),
        Kind::List { .. } => matches!(child, Kind::Item),
        _ => false,
    }
}

/// The text of an ATX heading after its opening `#`s: without the optional
/// closing sequence and the spaces around it (section 4.2).
fn atx_content(rest: &str) -> &str {
    let text = rest.trim_matches(|c| c == ' ' || c == '\t');
    let without_hashes = text.trim_end_matches('#');
    if without_hashes.len() == text.len() {
        return text;
    }
    if without_hashes.is_empty() {
        return "";
    }
    if without_hashes.ends_with([' ', '\t']) {
        return without_hashes.trim_end_matches([' ', '\t']);
    }
    text
}
