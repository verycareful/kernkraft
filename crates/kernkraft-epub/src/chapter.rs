// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The text of a chapter as blocks, and the way back.
//!
//! A block is a stretch of text between two elements that start a line of
//! their own (XHTML, EPUB 3.3 section 6.1). Every character shown knows where
//! it stands in the chapter's source, so an edit replaces only the characters
//! that were typed or removed, in the source itself. Nothing is written out
//! from a parsed tree: markup, references, white space and the XML
//! declaration stay as the book has them.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use crate::charset::{self, Decoded};
use crate::markup::{self, Change, Dialect, Id, Kind, Markup, CDATA_END, CDATA_START};
use crate::{EpubError, Style};

mod paragraphs;

pub(crate) use paragraphs::Restructured;

/// Elements that start on a line of their own.
const BLOCKS: [&str; 33] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "caption",
    "dd",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "td",
    "th",
];
/// The rows and groups of tables and the lists, which also break a line.
const BLOCK_GROUPS: [&str; 5] = ["tbody", "tfoot", "thead", "tr", "ul"];
/// Elements whose content is never shown.
const HIDDEN: [&str; 4] = ["head", "script", "style", "template"];
/// Elements that typing next to them does not extend.
const CLOSED: [&str; 4] = ["a", "sup", "sub", "ruby"];

const SPACE: &str = " ";
const LINE_BREAK: &str = "\n";
const NO_BREAK_SPACE: &str = "\u{a0}";
/// Elements that are a block with no text when all they hold is a line
/// break, which a reader shows as an empty line. A `p` is one with or without.
const BLANK_WITH_BREAK: [&str; 10] = ["dd", "dt", "h1", "h2", "h3", "h4", "h5", "h6", "li", "p"];
/// Spaces that a run of counts as one.
const SPACES: &str = " \t\u{c}\u{a0}";
const WHITE_SPACE: &str = " \t\u{c}\u{a0}\r\n";
/// Soft hyphen and zero width space: in the book, not in the text to edit or
/// search.
const INVISIBLE: &str = "\u{ad}\u{200b}";

/// What a block of text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// The level, 1 to 6.
    Heading(u8),
    Paragraph,
    ListItem,
    Quote,
    Preformatted,
    TableCell,
    Picture,
    Rule,
}

/// The looks text has by the elements around it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Looks {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub code: bool,
}

/// A stretch of a block's text with one look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub looks: Looks,
    /// Where it links to, as written.
    pub link: Option<String>,
}

/// Where a block stands in a list: its depth from 0, and whether the list
/// is numbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListPlace {
    pub level: u8,
    pub ordered: bool,
    /// The same for the blocks of one item, and no other in the chapter.
    pub item: usize,
}

/// Where a block stands in a table; tables count from 0 in the chapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellPlace {
    pub table: usize,
    pub row: usize,
    pub column: usize,
    pub header: bool,
}

/// A picture: the archive entry that holds it, where the book has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// `None` for a picture the book does not hold, such as one on the web.
    pub entry: Option<String>,
    pub alt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub text: String,
    pub runs: Vec<Run>,
    /// Whether the block reads from right to left by the nearest `dir` on or
    /// around it, or `None` when its text decides.
    pub rtl: Option<bool>,
    pub list: Option<ListPlace>,
    /// Whether it lies in a quotation.
    pub quote: bool,
    pub cell: Option<CellPlace>,
    pub picture: Option<Picture>,
    /// The ids in the source that a link leading to this block can name.
    pub anchors: Vec<String>,
}

/// Part of the source inside the element `parent`.
#[derive(Debug, Clone)]
struct Piece {
    from: usize,
    to: usize,
    parent: Id,
    cdata: bool,
}

/// One character as shown. A space or a line break also has the white space
/// after it, which shows as nothing.
#[derive(Debug, Clone)]
struct Token {
    key: String,
    pieces: Vec<Piece>,
}

#[derive(Debug, Clone)]
struct Segment {
    kind: BlockKind,
    /// The block element the text lies in; the element itself for a
    /// picture or a rule.
    owner: Id,
    tokens: Vec<Token>,
    /// White space is kept as written.
    pre: bool,
    /// An empty paragraph, shown only in a chapter with nothing else, unless
    /// it holds a line break.
    blank: bool,
    /// A blank that holds a line break.
    broken: bool,
}

impl Segment {
    fn holds_text(&self) -> bool {
        !matches!(self.kind, BlockKind::Picture | BlockKind::Rule)
    }

    fn text(&self) -> String {
        self.tokens.iter().map(|t| t.key.as_str()).collect()
    }
}

struct Place {
    at: usize,
    cdata: bool,
}

pub(crate) struct Chapter {
    pub(crate) markup: Markup,
    decoded: Decoded,
    lossless: bool,
    segments: Vec<Segment>,
    cells: HashMap<Id, CellPlace>,
    /// The entry the chapter is.
    entry: String,
}

/// Where each cell of each table stands, found in one pass over the chapter.
fn cells(markup: &Markup) -> HashMap<Id, CellPlace> {
    let mut places = HashMap::new();
    // For each table its number and rows so far; for each row its cells.
    let mut tables: HashMap<Id, (usize, usize)> = HashMap::new();
    let mut rows: HashMap<Id, (usize, usize, usize)> = HashMap::new();
    for id in markup.elements() {
        match markup.name(id).as_str() {
            "table" => {
                let number = tables.len();
                tables.insert(id, (number, 0));
            }
            "tr" => {
                let table = markup.ancestors(id).find(|a| tables.contains_key(a));
                if let Some(found) = table.and_then(|t| tables.get_mut(&t)) {
                    rows.insert(id, (found.0, found.1, 0));
                    found.1 += 1;
                }
            }
            name @ ("td" | "th") => {
                let row = markup.node(id).parent;
                if let Some((table, row, column)) = row.and_then(|r| rows.get_mut(&r)) {
                    let place = CellPlace {
                        table: *table,
                        row: *row,
                        column: *column,
                        header: name == "th",
                    };
                    places.insert(id, place);
                    *column += 1;
                }
            }
            _ => {}
        }
    }
    places
}

struct Walker<'a> {
    markup: &'a Markup,
    segments: Vec<Segment>,
    tokens: Vec<Token>,
    pictures: Vec<Segment>,
    /// The line breaks met so far.
    breaks: usize,
}

fn is_block(name: &str) -> bool {
    BLOCKS.contains(&name) || BLOCK_GROUPS.contains(&name)
}

impl Walker<'_> {
    fn walk(&mut self, id: Id, pre: bool) {
        match self.markup.node(id).kind {
            Kind::Text => self.text(id, pre, false),
            Kind::CData => self.text(id, pre, true),
            Kind::Element { .. } => self.element(id, pre),
        }
    }

    fn element(&mut self, id: Id, pre: bool) {
        let name = self.markup.name(id);
        let name = name.as_str();
        if HIDDEN.contains(&name) {
            return;
        }
        let block = is_block(name) || name == "hr";
        if block {
            self.flush(pre);
        }
        let pre = pre || name == "pre";
        let before = self.segments.len();
        let breaks = self.breaks;
        match name {
            "br" => self.line_break(id, pre),
            "img" | "image" => {
                self.pictures.push(Segment {
                    kind: BlockKind::Picture,
                    owner: id,
                    tokens: Vec::new(),
                    pre: false,
                    blank: false,
                    broken: false,
                });
            }
            "hr" => self.segments.push(Segment {
                kind: BlockKind::Rule,
                owner: id,
                tokens: Vec::new(),
                pre: false,
                blank: false,
                broken: false,
            }),
            _ => {
                for &child in &self.markup.node(id).children {
                    self.walk(child, pre);
                }
            }
        }
        if block {
            self.flush(pre);
            let broken = self.breaks > breaks && BLANK_WITH_BREAK.contains(&name);
            if (name == "p" || broken) && self.segments.len() == before {
                self.segments.push(Segment {
                    kind: self.kind(id),
                    owner: id,
                    tokens: Vec::new(),
                    pre,
                    blank: true,
                    broken,
                });
            }
        }
    }

    fn space(&mut self, piece: Piece) {
        let Some(last) = self.tokens.last_mut() else {
            return;
        };
        if last.key == SPACE || last.key == LINE_BREAK {
            last.pieces.push(piece);
        } else {
            self.tokens.push(Token {
                key: SPACE.to_owned(),
                pieces: vec![piece],
            });
        }
    }

    fn character(&mut self, key: String, piece: Piece) {
        if key.chars().all(|c| INVISIBLE.contains(c)) {
            if let Some(last) = self.tokens.last_mut() {
                last.pieces.push(piece);
            }
            return;
        }
        self.tokens.push(Token {
            key,
            pieces: vec![piece],
        });
    }

    fn text(&mut self, id: Id, pre: bool, cdata: bool) {
        let node = self.markup.node(id);
        let Some(parent) = node.parent else { return };
        let source = &self.markup.source;
        let (mut at, mut end) = (node.span.start, node.span.end);
        if cdata {
            at += CDATA_START.len();
            if source[..end].ends_with(CDATA_END) {
                end -= CDATA_END.len();
            }
        }
        while at < end {
            let rest = &source[at..end];
            let Some(first) = rest.chars().next() else {
                break;
            };
            let (length, key) = match markup::reference(rest).filter(|_| !cdata && first == '&') {
                Some(found) => found,
                None if rest.starts_with("\r\n") => (2, LINE_BREAK.to_owned()),
                None => (first.len_utf8(), first.to_string()),
            };
            let piece = Piece {
                from: at,
                to: at + length,
                parent,
                cdata,
            };
            if pre {
                let key = if key == "\r" {
                    LINE_BREAK.to_owned()
                } else {
                    key
                };
                self.character(key, piece);
            } else if key.chars().all(|c| WHITE_SPACE.contains(c)) {
                self.space(piece);
            } else {
                self.character(key, piece);
            }
            at += length;
        }
    }

    fn line_break(&mut self, id: Id, pre: bool) {
        self.breaks += 1;
        let node = self.markup.node(id);
        let piece = Piece {
            from: node.span.start,
            to: node.span.end,
            parent: node.parent.unwrap_or(id),
            cdata: false,
        };
        let mut pieces = Vec::new();
        // White space before a break shows as nothing.
        if !pre && self.tokens.last().is_some_and(|t| t.key == SPACE) {
            pieces = self.tokens.pop().map(|t| t.pieces).unwrap_or_default();
        }
        pieces.push(piece);
        self.tokens.push(Token {
            key: LINE_BREAK.to_owned(),
            pieces,
        });
    }

    fn flush(&mut self, pre: bool) {
        let mut tokens = std::mem::take(&mut self.tokens);
        if !pre {
            let blank = |t: &Token| t.key == SPACE || t.key == LINE_BREAK;
            while tokens.last().is_some_and(blank) {
                tokens.pop();
            }
            let lead = tokens.iter().take_while(|t| blank(t)).count();
            tokens.drain(..lead);
        }
        if let Some(piece) = tokens.first().and_then(|t| t.pieces.first()) {
            let owner = self
                .markup
                .ancestors(piece.parent)
                .find(|&a| is_block(&self.markup.name(a)))
                .unwrap_or(piece.parent);
            self.segments.push(Segment {
                kind: self.kind(owner),
                owner,
                tokens,
                pre,
                blank: false,
                broken: false,
            });
        }
        self.segments.append(&mut self.pictures);
    }

    fn kind(&self, owner: Id) -> BlockKind {
        let markup = self.markup;
        if markup.ancestors(owner).any(|a| markup.name(a) == "pre") {
            return BlockKind::Preformatted;
        }
        match markup.name(owner).as_str() {
            "h1" => BlockKind::Heading(1),
            "h2" => BlockKind::Heading(2),
            "h3" => BlockKind::Heading(3),
            "h4" => BlockKind::Heading(4),
            "h5" => BlockKind::Heading(5),
            "h6" => BlockKind::Heading(6),
            "li" => BlockKind::ListItem,
            "blockquote" => BlockKind::Quote,
            "td" | "th" => BlockKind::TableCell,
            _ => BlockKind::Paragraph,
        }
    }
}

impl Chapter {
    pub fn read(bytes: &[u8], depth_limit: usize, entry: &str) -> Result<Chapter, EpubError> {
        let mut decoded = charset::decode(bytes);
        let lossless = decoded.is_lossless(bytes);
        let source = std::mem::take(&mut decoded.text);
        let markup = Markup::parse(source, Dialect::Html, depth_limit, entry)?;
        let mut walker = Walker {
            markup: &markup,
            segments: Vec::new(),
            tokens: Vec::new(),
            pictures: Vec::new(),
            breaks: 0,
        };
        match markup.first("body") {
            Some(body) => walker.walk(body, false),
            None => {
                for &id in &markup.top {
                    walker.walk(id, false);
                }
            }
        }
        walker.flush(false);
        let mut segments = walker.segments;
        let written = segments
            .iter()
            .any(|s| !s.blank && !matches!(s.kind, BlockKind::Heading(_)));
        segments.retain(|s| !s.blank || s.broken || !written);
        Ok(Chapter {
            cells: cells(&markup),
            markup,
            decoded,
            lossless,
            segments,
            entry: entry.to_owned(),
        })
    }

    /// The text of each block, empty for a picture or a rule.
    fn texts(&self) -> Vec<String> {
        self.segments.iter().map(Segment::text).collect()
    }

    /// The text a block holds as the chapter is, or `None` for a block that
    /// holds no text.
    pub fn base_text(&self, block: usize) -> Option<String> {
        self.segments
            .get(block)
            .filter(|s| s.holds_text())
            .map(Segment::text)
    }

    /// The blocks, with no picture entries resolved.
    pub fn blocks(&self) -> Vec<Block> {
        let mut blocks: Vec<Block> = self.segments.iter().map(|s| self.block(s)).collect();
        for (at, id) in self.anchors() {
            if let Some(block) = blocks.get_mut(at) {
                block.anchors.push(id);
            }
        }
        blocks
    }

    /// Every id shown, with the block it leads to: the first that lies in the
    /// element, else the first after it, else the last.
    fn anchors(&self) -> Vec<(usize, String)> {
        let markup = &self.markup;
        let mut holds: HashMap<Id, usize> = HashMap::new();
        let mut starts = Vec::with_capacity(self.segments.len());
        for (at, segment) in self.segments.iter().enumerate() {
            let pieces = segment.tokens.iter().filter_map(|t| t.pieces.first());
            let start = pieces
                .clone()
                .next()
                .map_or(markup.node(segment.owner).span.start, |p| p.from);
            starts.push(start);
            for inside in std::iter::once(segment.owner).chain(pieces.map(|p| p.parent)) {
                for element in markup.ancestors(inside) {
                    // What is held already has its ancestors held too.
                    if holds.contains_key(&element) {
                        break;
                    }
                    holds.insert(element, at);
                }
            }
        }
        let Some(last) = starts.len().checked_sub(1) else {
            return Vec::new();
        };
        markup
            .elements()
            .filter(|&e| {
                !markup
                    .ancestors(e)
                    .any(|a| HIDDEN.contains(&markup.name(a).as_str()))
            })
            .filter_map(|e| {
                let id = markup
                    .attr(e, "id")
                    .or_else(|| markup.attr(e, "name").filter(|_| markup.name(e) == "a"))?;
                let at = holds.get(&e).copied().unwrap_or_else(|| {
                    let from = markup.node(e).span.start;
                    starts.partition_point(|&start| start < from).min(last)
                });
                Some((at, id.to_owned()))
            })
            .collect()
    }

    fn block(&self, segment: &Segment) -> Block {
        let markup = &self.markup;
        let owner = segment.owner;
        let rtl = markup
            .ancestors(owner)
            .find_map(
                |a| match markup.attr(a, "dir")?.to_ascii_lowercase().as_str() {
                    "rtl" => Some(Some(true)),
                    "ltr" => Some(Some(false)),
                    "auto" => Some(None),
                    _ => None,
                },
            )
            .flatten();
        let list = markup
            .ancestors(owner)
            .find(|&a| markup.name(a) == "li")
            .map(|li| {
                let lists: Vec<String> = markup
                    .ancestors(li)
                    .map(|a| markup.name(a))
                    .filter(|n| n == "ul" || n == "ol")
                    .collect();
                ListPlace {
                    level: u8::try_from(lists.len().saturating_sub(1)).unwrap_or(u8::MAX),
                    ordered: lists.first().is_some_and(|n| n == "ol"),
                    item: li,
                }
            });
        let picture = (segment.kind == BlockKind::Picture).then(|| Picture {
            entry: None,
            alt: markup.attr(owner, "alt").unwrap_or_default().to_owned(),
        });
        let mut runs: Vec<Run> = Vec::new();
        for token in &segment.tokens {
            let parent = token.pieces.first().map_or(owner, |p| p.parent);
            let (looks, link) = self.looks(parent);
            match runs.last_mut() {
                Some(run) if run.looks == looks && run.link == link => {
                    run.text.push_str(&token.key)
                }
                _ => runs.push(Run {
                    text: token.key.clone(),
                    looks,
                    link,
                }),
            }
        }
        Block {
            kind: segment.kind,
            text: segment.text(),
            runs,
            rtl,
            list,
            quote: markup
                .ancestors(owner)
                .any(|a| markup.name(a) == "blockquote"),
            cell: self.cell(owner),
            picture,
            anchors: Vec::new(),
        }
    }

    fn looks(&self, inside: Id) -> (Looks, Option<String>) {
        let mut looks = Looks::default();
        let mut link = None;
        for a in self.markup.ancestors(inside) {
            match self.markup.name(a).as_str() {
                "b" | "strong" => looks.bold = true,
                "i" | "em" | "cite" | "dfn" | "var" => looks.italic = true,
                "u" | "ins" => looks.underline = true,
                "s" | "del" | "strike" => looks.strike = true,
                "sup" => looks.superscript = true,
                "sub" => looks.subscript = true,
                "code" | "kbd" | "samp" | "tt" | "pre" => looks.code = true,
                "a" if link.is_none() => link = self.markup.attr(a, "href").map(str::to_owned),
                _ => {}
            }
        }
        (looks, link)
    }

    fn cell(&self, owner: Id) -> Option<CellPlace> {
        self.markup
            .ancestors(owner)
            .find_map(|a| self.cells.get(&a).copied())
    }

    /// The source of a picture block's element, as written.
    pub fn picture_source(&self, block: usize) -> Option<&str> {
        let segment = self.segments.get(block)?;
        if segment.kind != BlockKind::Picture {
            return None;
        }
        self.markup
            .attr(segment.owner, "src")
            .or_else(|| self.markup.attr_local(segment.owner, "href"))
    }

    /// The chapter with the text of the blocks in `edits` replaced. Refused
    /// where the result would not read as it should: the edit then has no
    /// safe place in this source.
    pub fn write(&self, edits: &BTreeMap<usize, String>) -> Result<Vec<u8>, EpubError> {
        if !self.lossless {
            return Err(EpubError::Encoding {
                entry: self.entry.clone(),
            });
        }
        let no_place = || EpubError::NoPlace {
            entry: self.entry.clone(),
        };
        let changes = self.edit_changes(edits)?;
        let out = markup::splice(&self.markup.source, changes).ok_or_else(no_place)?;
        let bytes = self.decoded.encode(&out).ok_or_else(no_place)?;

        let expected: Vec<String> = self
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.holds_text())
            .map(|(index, s)| visible(&edits.get(&index).cloned().unwrap_or_else(|| s.text())))
            .filter(|t| !t.is_empty())
            .collect();
        let depth = self.markup.source.len();
        let result = Chapter::read(&bytes, depth, &self.entry)?;
        let got: Vec<String> = result
            .segments
            .iter()
            .filter(|s| s.holds_text())
            .map(|s| visible(&s.text()))
            .filter(|t| !t.is_empty())
            .collect();
        if got != expected {
            return Err(no_place());
        }
        Ok(bytes)
    }

    /// What `edits` change in the source.
    fn edit_changes(&self, edits: &BTreeMap<usize, String>) -> Result<Vec<Change>, EpubError> {
        let mut changes = Vec::new();
        for (&index, text) in edits {
            let segment = self.segments.get(index).filter(|s| s.holds_text());
            let segment = segment.ok_or(EpubError::NoBlock(index))?;
            self.changes(segment, text, &mut changes);
        }
        Ok(changes)
    }

    /// The blocks as they read after `edits`, one for each block of this
    /// chapter: a block whose text was all removed stays, empty.
    pub fn edited_blocks(&self, edits: &BTreeMap<usize, String>) -> Result<Vec<Block>, EpubError> {
        let mut blocks = self.blocks();
        if edits.is_empty() {
            return Ok(blocks);
        }
        let result = Chapter::read(&self.write(edits)?, self.markup.source.len(), &self.entry)?;
        let mut read = result
            .segments
            .iter()
            .filter(|s| s.holds_text() && !visible(&s.text()).is_empty())
            .map(|s| result.block(s));
        for (index, (block, text)) in blocks.iter_mut().zip(self.texts()).enumerate() {
            if !self.segments[index].holds_text() {
                continue;
            }
            let now = edits.get(&index).unwrap_or(&text);
            if visible(now).is_empty() {
                block.text.clear();
                block.runs.clear();
            } else if let Some(read) = read.next() {
                block.text = read.text;
                block.runs = read.runs;
            }
        }
        Ok(blocks)
    }

    // Writing

    /// The chapter with the bytes `span` of a block's text given `style`, or
    /// with it taken away.
    pub fn format(
        &self,
        block: usize,
        span: Range<usize>,
        style: Style,
        on: bool,
    ) -> Result<Vec<u8>, EpubError> {
        let segment = self.segments.get(block).filter(|s| s.holds_text());
        let segment = segment.ok_or(EpubError::NoBlock(block))?;
        // The tokens the bytes cover, whole.
        let mut at = 0;
        let mut starts = Vec::with_capacity(segment.tokens.len() + 1);
        for token in &segment.tokens {
            starts.push(at);
            at += token.key.len();
        }
        starts.push(at);
        let bad = || EpubError::BadValue(format!("the place {}..{}", span.start, span.end));
        let from = starts
            .iter()
            .position(|&s| s == span.start)
            .ok_or_else(bad)?;
        let to = starts.iter().position(|&s| s == span.end).ok_or_else(bad)?;
        if from >= to {
            return Err(bad());
        }
        let pieces: Vec<&Piece> = segment.tokens[from..to]
            .iter()
            .flat_map(|t| &t.pieces)
            .collect();
        let changes = match on {
            true => self.wrap(&pieces, style),
            false => self.unwrap_style(segment.owner, &pieces, style),
        };
        self.checked(changes)
    }

    /// Puts an element of `style` around each run of `pieces` in one element
    /// that does not have the look yet.
    fn wrap(&self, pieces: &[&Piece], style: Style) -> Vec<Change> {
        let tag = match style {
            Style::Bold => "b",
            Style::Italic => "i",
            Style::Underline => "u",
            Style::Strike => "s",
        };
        let mut changes = Vec::new();
        let mut at = 0;
        while at < pieces.len() {
            let first = pieces[at];
            let mut last = first;
            while let Some(next) = pieces
                .get(at + 1)
                .filter(|p| p.parent == first.parent && p.cdata == first.cdata)
            {
                last = next;
                at += 1;
            }
            at += 1;
            if has_style(&self.looks(first.parent).0, style) {
                continue;
            }
            let (open, close) = match first.cdata {
                true => (
                    format!("{CDATA_END}<{tag}>{CDATA_START}"),
                    format!("{CDATA_END}</{tag}>{CDATA_START}"),
                ),
                false => (format!("<{tag}>"), format!("</{tag}>")),
            };
            changes.push(Change::insert(first.from, open));
            changes.push(Change::insert(last.to, close));
        }
        changes
    }

    /// Splits each element that gives the look around `pieces`, so that they
    /// lie outside it and what is around them stays within.
    fn unwrap_style(&self, owner: Id, pieces: &[&Piece], style: Style) -> Vec<Change> {
        let markup = &self.markup;
        let gives = |id: Id| {
            let name = markup.name(id);
            match style {
                Style::Bold => matches!(name.as_str(), "b" | "strong"),
                Style::Italic => matches!(name.as_str(), "i" | "em" | "cite" | "dfn" | "var"),
                Style::Underline => matches!(name.as_str(), "u" | "ins"),
                Style::Strike => matches!(name.as_str(), "s" | "del" | "strike"),
            }
        };
        let within = |id: Id| markup.ancestors(id).take_while(move |&a| a != owner);
        // The outermost element with the look around each piece.
        let mut styled: Vec<(Id, &Piece, &Piece)> = Vec::new();
        for &piece in pieces {
            let Some(element) = within(piece.parent).filter(|&a| gives(a)).last() else {
                continue;
            };
            match styled.iter_mut().find(|s| s.0 == element) {
                Some(found) => found.2 = piece,
                None => styled.push((element, piece, piece)),
            }
        }
        let mut changes = Vec::new();
        for (element, first, last) in styled {
            let (start, end) = markup.tags(element);
            // The elements from the styled one down to a piece's parent.
            let chain = |piece: &Piece| -> Vec<Id> {
                let mut chain: Vec<Id> = markup
                    .ancestors(piece.parent)
                    .take_while(|&a| a != element)
                    .collect();
                chain.push(element);
                chain.reverse();
                chain
            };
            let cdata = |text: String, inside: bool| match inside {
                true => format!("{CDATA_END}{text}{CDATA_START}"),
                false => text,
            };
            let before = chain(first);
            let after = chain(last);
            let close = |ids: &[Id]| {
                ids.iter()
                    .rev()
                    .map(|&e| self.end_tag_of(e))
                    .collect::<String>()
            };
            let open = |ids: &[Id]| {
                ids.iter()
                    .map(|&e| self.start_tag_of(e))
                    .collect::<String>()
            };
            // Where nothing of the element would be left on a side, its tag
            // there goes instead of being split.
            let opened: String = before[1..]
                .iter()
                .map(|&e| &markup.source[markup.tags(e).0])
                .collect();
            if !first.cdata && markup.source[start.end..first.from] == opened {
                changes.push(Change {
                    span: start.clone(),
                    text: String::new(),
                });
            } else {
                changes.push(Change::insert(
                    first.from,
                    cdata(close(&before) + &open(&before[1..]), first.cdata),
                ));
            }
            let closed: String = after[1..]
                .iter()
                .rev()
                .filter_map(|&e| markup.tags(e).1)
                .map(|tag| &markup.source[tag])
                .collect();
            match end.filter(|end| !last.cdata && markup.source[last.to..end.start] == closed) {
                Some(end) => changes.push(Change {
                    span: end,
                    text: String::new(),
                }),
                None => changes.push(Change::insert(
                    last.to,
                    cdata(close(&after[1..]) + &open(&after), last.cdata),
                )),
            }
        }
        changes
    }

    /// An element's start tag, without an id: a second copy would not have
    /// its own.
    fn start_tag_of(&self, id: Id) -> String {
        let (start, _) = self.markup.tags(id);
        let tag = &self.markup.source[start];
        match self.markup.attr(id, "id") {
            Some(_) => markup::without_attribute(tag, "id"),
            None => tag.to_owned(),
        }
    }

    fn end_tag_of(&self, id: Id) -> String {
        match &self.markup.node(id).kind {
            Kind::Element { name, .. } => format!("</{name}>"),
            _ => String::new(),
        }
    }

    /// The chapter with a paragraph or heading made a heading of `level`, or a
    /// paragraph.
    pub fn set_heading(&self, block: usize, level: Option<u8>) -> Result<Vec<u8>, EpubError> {
        let segment = self.segments.get(block).filter(|s| s.holds_text());
        let owner = segment.ok_or(EpubError::NoBlock(block))?.owner;
        let name = match level {
            None => "p".to_owned(),
            Some(level @ 1..=6) => format!("h{level}"),
            Some(level) => return Err(EpubError::BadValue(format!("heading level {level}"))),
        };
        let held = self.markup.name(owner);
        if !matches!(held.as_str(), "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            return Err(EpubError::Refused(
                "only a paragraph or a heading changes kind",
            ));
        }
        let (start, end) = self.markup.tags(owner);
        let Kind::Element { name: written, .. } = &self.markup.node(owner).kind else {
            return Err(EpubError::NoBlock(block));
        };
        let new = format!("{}{name}", self.markup.prefix(owner));
        let mut changes = vec![Change {
            span: start.start + 1..start.start + 1 + written.len(),
            text: new.clone(),
        }];
        if let Some(end) = end {
            changes.push(Change {
                span: end,
                text: format!("</{new}>"),
            });
        }
        self.checked(changes)
    }

    /// The source with `changes`, which must leave every block's text as it
    /// reads now.
    fn checked(&self, changes: Vec<Change>) -> Result<Vec<u8>, EpubError> {
        if !self.lossless {
            return Err(EpubError::Encoding {
                entry: self.entry.clone(),
            });
        }
        let no_place = || EpubError::NoPlace {
            entry: self.entry.clone(),
        };
        let out = markup::splice(&self.markup.source, changes).ok_or_else(no_place)?;
        let bytes = self.decoded.encode(&out).ok_or_else(no_place)?;
        let result = Chapter::read(&bytes, self.markup.source.len(), &self.entry)?;
        if result.texts() != self.texts() {
            return Err(no_place());
        }
        Ok(bytes)
    }

    fn changes(&self, segment: &Segment, text: &str, out: &mut Vec<Change>) {
        let old = &segment.tokens;
        let new = typed(text, segment.pre);
        let keys: Vec<String> = new
            .iter()
            .map(|t| {
                if !segment.pre && t.chars().all(|c| SPACES.contains(c)) {
                    SPACE.to_owned()
                } else {
                    t.clone()
                }
            })
            .collect();
        let old_keys: Vec<&str> = old.iter().map(|t| t.key.as_str()).collect();
        let kept = common_tokens(&old_keys, &keys);
        let kept = self.along_markup(old, &keys, kept);
        let (mut old_at, mut new_at) = (0, 0);
        for (old_kept, new_kept) in kept.into_iter().chain([(old.len(), new.len())]) {
            if new_at < new_kept {
                let written: String = new[new_at..new_kept]
                    .iter()
                    .map(|t| self.escaped(t, segment.pre))
                    .collect();
                if old.is_empty() && self.self_closed(segment.owner) {
                    // `<p/>` is opened to hold the text.
                    let (start, _) = self.markup.tags(segment.owner);
                    let Kind::Element { name, .. } = &self.markup.node(segment.owner).kind else {
                        return;
                    };
                    out.push(Change {
                        span: start.end - 2..start.end,
                        text: format!(">{written}</{name}>"),
                    });
                } else {
                    let place = self.place_for(segment.owner, old, old_at, old_kept);
                    out.push(Change {
                        span: place.at..place.at,
                        text: if place.cdata {
                            format!("{CDATA_END}{written}{CDATA_START}")
                        } else {
                            written
                        },
                    });
                }
            }
            for token in &old[old_at..old_kept] {
                out.extend(token.pieces.iter().map(|p| Change {
                    span: p.from..p.to,
                    text: String::new(),
                }));
            }
            old_at = old_kept + 1;
            new_at = new_kept + 1;
        }
    }

    fn self_closed(&self, id: Id) -> bool {
        let (start, end) = self.markup.tags(id);
        end.is_none() && self.markup.source[start].ends_with("/>")
    }

    /// `kept` with each deletion or insertion moved, where the text allows it,
    /// to the edges of the markup. Deleting `two ` from
    /// `<b>two</b> <i>three</i>` reads the same as deleting `wo t`, which
    /// would leave the first letter of `three` bold.
    fn along_markup(
        &self,
        old: &[Token],
        keys: &[String],
        mut out: Vec<(usize, usize)>,
    ) -> Vec<(usize, usize)> {
        let edge = |at: usize| {
            let before = at
                .checked_sub(1)
                .and_then(|i| old.get(i))
                .and_then(|t| t.pieces.last())
                .map(|p| p.parent);
            let here = old.get(at).and_then(|t| t.pieces.first()).map(|p| p.parent);
            usize::from(before != here)
        };
        for gap in 0..=out.len() {
            let (old_end, new_end) = out.get(gap).copied().unwrap_or((old.len(), keys.len()));
            let (old_start, new_start) = gap
                .checked_sub(1)
                .and_then(|i| out.get(i))
                .map_or((0, 0), |&(o, n)| (o + 1, n + 1));
            let removed = old_end - old_start;
            let typed = new_end - new_start;
            if (removed == 0) == (typed == 0) {
                continue;
            }
            let mut best = 0;
            let mut best_edges = edge(old_start) + edge(old_end);
            let mut shift = 0;
            while let Some(moved) = gap.checked_sub(1 + shift).and_then(|i| out.get(i)) {
                if old_start < 1 + shift
                    || new_start < 1 + shift
                    || *moved != (old_start - 1 - shift, new_start - 1 - shift)
                    || old[old_end - 1 - shift].key != keys[new_end - 1 - shift]
                {
                    break;
                }
                shift += 1;
                let edges = edge(old_start - shift) + edge(old_end - shift);
                if edges > best_edges {
                    best = shift;
                    best_edges = edges;
                }
            }
            for s in 0..best {
                out[gap - 1 - s] = (old_end - 1 - s, new_end - 1 - s);
            }
        }
        out
    }

    /// Where text typed in place of `old` from `from` until `to` goes. A
    /// replacement goes where the text it replaces was. Other text continues
    /// what is before it, except that text typed at either end of a link or a
    /// note reference is not part of it.
    fn place_for(&self, block: Id, old: &[Token], from: usize, to: usize) -> Place {
        if let Some(piece) = old[from..to].iter().find_map(|t| t.pieces.first()) {
            return Place {
                at: piece.from,
                cdata: piece.cdata,
            };
        }
        let previous = from
            .checked_sub(1)
            .and_then(|i| old.get(i))
            .and_then(|t| t.pieces.last());
        let next = old.get(to).and_then(|t| t.pieces.first());
        if let Some(previous) = previous {
            let left = self.closed_between(block, previous.parent, next.map(|p| p.parent));
            return match left {
                Some(left) => Place {
                    at: self.markup.node(left).span.end.max(previous.to),
                    cdata: false,
                },
                None => Place {
                    at: previous.to,
                    cdata: previous.cdata,
                },
            };
        }
        if let Some(next) = next {
            let before = from
                .checked_sub(2)
                .and_then(|i| old.get(i))
                .and_then(|t| t.pieces.last());
            return match self.closed_between(block, next.parent, before.map(|p| p.parent)) {
                Some(entered) => Place {
                    at: self.markup.node(entered).span.start,
                    cdata: false,
                },
                None => Place {
                    at: next.from,
                    cdata: next.cdata,
                },
            };
        }
        Place {
            at: self.markup.tags(block).0.end,
            cdata: false,
        }
    }

    /// The outermost link or note reference in `block` that holds `inside`
    /// and not `outside`.
    fn closed_between(&self, block: Id, inside: Id, outside: Option<Id>) -> Option<Id> {
        let up_to = |id: Id| self.markup.ancestors(id).take_while(move |&a| a != block);
        let shared: Vec<Id> = outside.map(|o| up_to(o).collect()).unwrap_or_default();
        up_to(inside)
            .filter(|&e| CLOSED.contains(&self.markup.name(e).as_str()) && !shared.contains(&e))
            .last()
    }

    /// A typed token as it is written.
    fn escaped(&self, token: &str, pre: bool) -> String {
        match token {
            LINE_BREAK if !pre => "<br/>".to_owned(),
            "&" => "&amp;".to_owned(),
            "<" => "&lt;".to_owned(),
            ">" => "&gt;".to_owned(),
            _ if token.chars().all(|c| self.decoded.charset.holds(c)) => token.to_owned(),
            _ => token
                .chars()
                .map(|c| format!("&#x{:x};", u32::from(c)))
                .collect(),
        }
    }
}

/// The Char production of XML 1.0, section 2.2, less the carriage return.
pub(crate) fn allowed_in_xml(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}

/// `text` as tokens: a run of spaces is one, and what XML cannot hold is left
/// out. Where white space is kept, every character is a token.
fn typed(text: &str, pre: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in text
        .replace("\r\n", LINE_BREAK)
        .replace('\r', LINE_BREAK)
        .chars()
    {
        if !allowed_in_xml(c) {
            continue;
        }
        if pre || !SPACES.contains(c) {
            out.push(c.to_string());
            continue;
        }
        let no_break = NO_BREAK_SPACE.starts_with(c);
        match out.last_mut() {
            Some(last) if last.chars().all(|c| SPACES.contains(c)) => {
                if no_break {
                    last.push(c);
                }
            }
            _ => out.push(if no_break {
                c.to_string()
            } else {
                SPACE.to_owned()
            }),
        }
    }
    out
}

/// `text` without what the layout decides: two texts that differ only there
/// are the same edit.
pub(crate) fn visible(text: &str) -> String {
    text.chars()
        .filter(|&c| !WHITE_SPACE.contains(c) && !INVISIBLE.contains(c) && allowed_in_xml(c))
        .collect()
}

/// A longest common subsequence of `old` and `new`, as pairs of positions in
/// order. Memory is linear (Hirschberg's division).
fn common_tokens(old: &[&str], new: &[String]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    solve(old, new, 0..old.len(), 0..new.len(), &mut out);
    out
}

/// The lengths of the common subsequences of `old` with each prefix of
/// `new`, or with each suffix when reading backwards.
fn lengths(old: &[&str], new: &[String], backwards: bool) -> Vec<usize> {
    let mut previous = vec![0; new.len() + 1];
    let mut row = vec![0; new.len() + 1];
    for i in 0..old.len() {
        let token = old[if backwards { old.len() - 1 - i } else { i }];
        for j in 1..=new.len() {
            let other = &new[if backwards { new.len() - j } else { j - 1 }];
            row[j] = if token == other {
                previous[j - 1] + 1
            } else {
                previous[j].max(row[j - 1])
            };
        }
        std::mem::swap(&mut previous, &mut row);
    }
    previous
}

fn solve(
    old: &[&str],
    new: &[String],
    old_span: Range<usize>,
    new_span: Range<usize>,
    out: &mut Vec<(usize, usize)>,
) {
    let (mut a, mut b) = (old_span.start, old_span.end);
    let (mut c, mut d) = (new_span.start, new_span.end);
    while a < b && c < d && old[a] == new[c] {
        out.push((a, c));
        a += 1;
        c += 1;
    }
    let mut tail = Vec::new();
    while a < b && c < d && old[b - 1] == new[d - 1] {
        b -= 1;
        d -= 1;
        tail.push((b, d));
    }
    if (b - a).saturating_mul(d - c) > MOST_COMPARED {
        resync(old, new, a..b, c..d, out);
    } else if b - a == 1 {
        if let Some(found) = (c..d).find(|&at| new[at] == old[a]) {
            out.push((a, found));
        }
    } else if b - a > 1 && d > c {
        let middle = (a + b) / 2;
        let head = lengths(&old[a..middle], &new[c..d], false);
        let rest = lengths(&old[middle..b], &new[c..d], true);
        let mut split = 0;
        for k in 1..=d - c {
            if head[k] + rest[d - c - k] > head[split] + rest[d - c - split] {
                split = k;
            }
        }
        solve(old, new, a..middle, c..c + split, out);
        solve(old, new, middle..b, c + split..d, out);
    }
    out.extend(tail.into_iter().rev());
}

/// The pairs of token counts beyond which the longest common subsequence,
/// whose time is their product, is not looked for.
const MOST_COMPARED: usize = 4_000_000;
/// How far ahead [`resync`] looks for the two texts to agree again.
const LOOKED_AHEAD: usize = 64;

/// A common subsequence of two long spans in near linear time: equal tokens
/// are paired, and after a difference the nearest place where two in a row
/// agree again is taken. Changes spread through a long block, as a replace
/// all leaves them, are each short, so each is found.
fn resync(
    old: &[&str],
    new: &[String],
    old_span: Range<usize>,
    new_span: Range<usize>,
    out: &mut Vec<(usize, usize)>,
) {
    let (mut a, mut c) = (old_span.start, new_span.start);
    let agree = |a: usize, c: usize| {
        old[a] == new[c]
            && (a + 1 >= old_span.end || c + 1 >= new_span.end || old[a + 1] == new[c + 1])
    };
    while a < old_span.end && c < new_span.end {
        if old[a] == new[c] {
            out.push((a, c));
            a += 1;
            c += 1;
            continue;
        }
        let next = (1..=2 * LOOKED_AHEAD).find_map(|skipped| {
            (0..=skipped)
                .map(|of_old| (a + of_old, c + skipped - of_old))
                .find(|&(i, j)| i < old_span.end && j < new_span.end && agree(i, j))
        });
        // Nothing near agrees: both go on past what was looked at.
        (a, c) = next.unwrap_or((a + LOOKED_AHEAD, c + LOOKED_AHEAD));
    }
}

fn has_style(looks: &Looks, style: Style) -> bool {
    match style {
        Style::Bold => looks.bold,
        Style::Italic => looks.italic,
        Style::Underline => looks.underline,
        Style::Strike => looks.strike,
    }
}
