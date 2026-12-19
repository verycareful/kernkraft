// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Phase 1: the block structure (CommonMark 0.31.2, sections 2 to 5 and
//! appendix "Phase 1: block structure").
//!
//! Each line is matched against the open blocks from the document down; what
//! is left either starts new blocks or is added to the deepest open one as
//! text. Tabs are expanded to the next multiple of four columns only where
//! indentation is measured (section 2.2), and a tab may be consumed in part.

use super::{Kind, NodeId, Pos, Tree, ROOT};

const TAB_STOP: usize = 4;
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
}

struct Parser<'s> {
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
pub(super) fn parse_blocks(source: &str) -> Tree {
    let mut parser = Parser {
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

        // Step 2: a new block starts (none inside a code block).
        let maybe_lazy = matches!(self.kind(self.tip), Kind::Paragraph);
        let mut leaf_started = false;
        if !matches!(self.kind(container), Kind::CodeBlock { .. }) {
            self.find_first_nonspace();
            let indented = self.indent >= CODE_INDENT;
            if !indented && self.try_atx_heading(&mut container)
                || !indented && self.try_fenced_code(&mut container)
                || !indented
                    && matches!(self.kind(container), Kind::Paragraph)
                    && self.try_setext_heading(container)
                || !indented && self.try_thematic_break(&mut container)
            {
                leaf_started = true;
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
            }
        }

        // Step 3: the rest of the line is text.
        if leaf_started {
            // A heading, fence or break uses its whole line.
            self.last_line_length = line.len();
            return;
        }
        self.find_first_nonspace();
        let tip_is_paragraph = matches!(self.kind(self.tip), Kind::Paragraph);
        if !all_matched && !self.blank && tip_is_paragraph && container == last_matched {
            // A lazy continuation line of the open paragraph.
            let tip = self.tip;
            self.add_line(tip);
        } else {
            self.close_unmatched();
            if self.blank {
                if let Some(last) = self.tree.nodes[container].last_child {
                    self.state[last].last_line_blank = true;
                }
            }
            match self.kind(container) {
                Kind::CodeBlock { fenced: true, .. } => self.add_fenced_line(container),
                Kind::CodeBlock { fenced: false, .. } => self.add_line(container),
                Kind::Heading { .. } | Kind::ThematicBreak => {}
                Kind::Paragraph if !self.blank => self.add_line(container),
                _ if self.blank => {}
                _ => {
                    let col = self.first_nonspace + 1;
                    self.advance_to_first_nonspace();
                    let para = self.add_child(container, Kind::Paragraph, col);
                    self.add_line(para);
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
            Kind::Heading { .. } | Kind::ThematicBreak => Continue::No,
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
        let info = info.to_owned();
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
        self.state[id].content.push_str(&text);
        self.tip = id;
    }

    fn add_fenced_line(&mut self, id: NodeId) {
        self.add_line(id);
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
        let ends_here = matches!(
            self.kind(id),
            Kind::Paragraph | Kind::CodeBlock { fenced: false, .. }
        ) || (matches!(self.kind(id), Kind::CodeBlock { fenced: true, .. })
            && self.tree.nodes[id].end == self.tree.nodes[id].start);
        if ends_here {
            self.set_end_before_this_line(id);
        }
        let content = std::mem::take(&mut self.state[id].content);
        match &mut self.tree.nodes[id].kind {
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
        parent
    }

    /// A block closed by a line that is not its own ends at the end of the
    /// previous line, or of its own last line of content.
    fn set_end_before_this_line(&mut self, id: NodeId) {
        let node = &mut self.tree.nodes[id];
        if node.end.line < self.line_number || node.end == node.start {
            let line = if self.state[id].open || node.start.line < self.line_number {
                self.line_number - 1
            } else {
                self.line_number
            };
            node.end = Pos {
                line: line.max(node.start.line),
                col: self.last_line_length,
            };
        }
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
        Kind::Document => !matches!(child, Kind::Text(_) | Kind::SoftBreak),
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
