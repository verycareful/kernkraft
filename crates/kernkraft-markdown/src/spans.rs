// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The Markdown syntax in a source text, for an editor's colouring: each
//! piece as a byte range of the source and what it is, found by the same
//! parser [`render`](crate::render) uses, so the colours agree with the
//! preview.

use crate::front_matter::split_front_matter;
use crate::parse::autolink::addresses;
use crate::parse::{parse_marked, Extensions, Kind, MarkKind, NodeId, Pos, Tree};

/// What a [`Span`] of Markdown source is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SpanKind {
    /// A heading, its markers and text, setext underline included.
    Heading,
    /// `**strong**` or `__strong__`, delimiters included.
    Strong,
    /// `*emphasis*` or `_emphasis_`, delimiters included.
    Emphasis,
    /// `~~struck~~`, delimiters included.
    Strikethrough,
    /// A code span, backticks included.
    Code,
    /// A fenced or indented code block, fences included; a `math` fence too.
    CodeBlock,
    /// A block quote or an alert, from its first line to its last.
    Quote,
    /// A list item's marker, and its task box when it has one.
    ListMarker,
    /// A link, its text and destination.
    Link,
    /// An image, its description and source.
    Image,
    /// An address that is a link by itself: in `<` and `>`, or bare.
    Url,
    /// A thematic break.
    Rule,
    /// `$...$` or `$$...$$` maths, dollars included.
    Math,
    /// Raw HTML, inline or a block.
    Html,
    /// Front matter, both `---` lines included.
    FrontMatter,
}

/// A piece of Markdown syntax: the bytes `start..end` of the source, on
/// character boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: SpanKind,
}

/// The Markdown syntax in `source`, ordered by start and, for one start,
/// the longer first; pieces nest (emphasis inside a link inside a quote).
/// Inline syntax is found as the preview finds it; in the rare block whose
/// lines the parser rewrote (an inline footnote, a table cell with an
/// escaped bar) it is left out rather than placed wrongly. Never panics.
#[must_use]
pub fn source_spans(source: &str) -> Vec<Span> {
    // A byte order mark is not part of the text, as for `render`.
    let bom = if source.starts_with('\u{feff}') { 3 } else { 0 };
    let text = &source[bom..];
    let mut out = Vec::new();
    let (markdown, before) = match split_front_matter(text) {
        Some((block, rest)) => {
            // To the end of the closing `---`, without what follows it.
            let end = block.trim_end().len();
            out.push(Span {
                start: 0,
                end,
                kind: SpanKind::FrontMatter,
            });
            (rest, block.len())
        }
        None => (text, 0),
    };
    // The parser reads U+0000 as U+FFFD, three bytes for one: its offsets
    // are counted back to the source's.
    let cleaned;
    let (parsed, nuls) = if markdown.contains('\0') {
        cleaned = markdown.replace('\0', "\u{FFFD}");
        let nuls: Vec<usize> = markdown
            .bytes()
            .enumerate()
            .filter(|&(_, b)| b == 0)
            .map(|(i, _)| i)
            .collect();
        (cleaned.as_str(), nuls)
    } else {
        (markdown, Vec::new())
    };
    let cleaned_at: Vec<usize> = nuls
        .iter()
        .enumerate()
        .map(|(k, &nul)| nul + 2 * k)
        .collect();
    let mut found = markdown_spans(parsed);
    for span in &mut found {
        span.start = bom + before + uncleaned(&nuls, &cleaned_at, span.start);
        span.end = bom + before + uncleaned(&nuls, &cleaned_at, span.end);
    }
    for span in &mut out {
        span.start += bom;
        span.end += bom;
    }
    out.extend(found);
    out.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    out.dedup();
    out
}

/// An offset of the cleaned text (each U+0000 made U+FFFD) as one of the
/// text before; one inside a replacement counts its U+0000. `cleaned` holds
/// where each U+0000 is in the cleaned text, in order, so each lookup is a
/// binary search.
fn uncleaned(nuls: &[usize], cleaned: &[usize], at: usize) -> usize {
    // The replacements that start before `at`; each made the text 2 bytes
    // longer.
    let before = cleaned.partition_point(|&c| c < at);
    if let Some(k) = before.checked_sub(1) {
        // Inside the last of them: the U+0000 itself.
        if at < cleaned[k] + 3 {
            return nuls[k] + 1;
        }
    }
    at - 2 * before
}

/// Where each line of `source` starts and how long it is, without its line
/// ending (`\n`, `\r\n` or `\r`), as the parser splits it.
struct Lines<'s> {
    source: &'s str,
    starts: Vec<(usize, usize)>,
}

impl<'s> Lines<'s> {
    fn new(source: &'s str) -> Self {
        let bytes = source.as_bytes();
        let mut starts = Vec::new();
        let mut start = 0;
        while start < bytes.len() {
            let mut i = start;
            while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            starts.push((start, i - start));
            if i < bytes.len() && bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                i += 1;
            }
            start = i + 1;
        }
        Self { source, starts }
    }

    /// 1-based line `n`, without its ending, and where it starts.
    fn line(&self, n: usize) -> Option<(usize, &'s str)> {
        let &(start, len) = self.starts.get(n.checked_sub(1)?)?;
        Some((start, &self.source[start..start + len]))
    }

    /// The byte of `pos` (its column counts bytes from 1), clamped to its
    /// line; `inclusive` takes the end of the character there.
    fn byte(&self, pos: Pos, inclusive: bool) -> Option<usize> {
        let (start, line) = self.line(pos.line)?;
        let mut at = pos.col.saturating_sub(1).min(line.len());
        while !line.is_char_boundary(at) {
            at -= 1;
        }
        if inclusive {
            at += line[at..].chars().next().map_or(0, char::len_utf8);
        }
        Some(start + at)
    }
}

/// The spans of Markdown with no front matter.
fn markdown_spans(source: &str) -> Vec<Span> {
    let (tree, texts) = parse_marked(source, Extensions::all());
    let lines = Lines::new(source);
    let mut out = Vec::new();
    block_spans(&tree, &lines, &mut out);
    // The marks by block, so each block reads only its own.
    let mut marks = tree.marks.clone().unwrap_or_default();
    marks.sort_by_key(|m| m.block);
    for (block, text) in &texts {
        let Some(map) = text_map(&tree, &lines, *block, text) else {
            continue;
        };
        let first = marks.partition_point(|m| m.block < *block);
        let count = marks[first..].partition_point(|m| m.block == *block);
        let mut covered: Vec<(usize, usize)> = Vec::new();
        for mark in &marks[first..first + count] {
            let (Some(start), Some(end)) = (map.source(mark.from), map.source(mark.to)) else {
                continue;
            };
            if matches!(
                mark.kind,
                MarkKind::Code
                    | MarkKind::Link
                    | MarkKind::Image
                    | MarkKind::Url
                    | MarkKind::Html
                    | MarkKind::Math
            ) {
                covered.push((mark.from, mark.to));
            }
            out.push(Span {
                start,
                end,
                kind: match mark.kind {
                    MarkKind::Code => SpanKind::Code,
                    MarkKind::Math => SpanKind::Math,
                    MarkKind::Link => SpanKind::Link,
                    MarkKind::Image => SpanKind::Image,
                    MarkKind::Url => SpanKind::Url,
                    MarkKind::Html => SpanKind::Html,
                    MarkKind::Emph => SpanKind::Emphasis,
                    MarkKind::Strong => SpanKind::Strong,
                    MarkKind::Strikethrough => SpanKind::Strikethrough,
                },
            });
        }
        // Bare addresses, outside the code, links, raw HTML and maths the
        // parser found, as its autolink extension finds them.
        covered.sort_unstable();
        for (from, to) in addresses(text) {
            // The covered ranges do not overlap one another (the parser
            // reads each once), so the one before `to` decides.
            let before = covered.partition_point(|&(a, _)| a < to);
            if before > 0 && covered[before - 1].1 > from {
                continue;
            }
            if let (Some(start), Some(end)) = (map.source(from), map.source(to)) {
                out.push(Span {
                    start,
                    end,
                    kind: SpanKind::Url,
                });
            }
        }
    }
    out
}

/// The spans of the blocks themselves.
fn block_spans(tree: &Tree, lines: &Lines<'_>, out: &mut Vec<Span>) {
    let mut stack = vec![crate::parse::ROOT];
    while let Some(id) = stack.pop() {
        let node = &tree.nodes[id];
        let kind = match &node.kind {
            Kind::Heading { .. } => Some(SpanKind::Heading),
            Kind::CodeBlock { .. } | Kind::MathBlock { .. } => Some(SpanKind::CodeBlock),
            Kind::BlockQuote | Kind::Alert { .. } => Some(SpanKind::Quote),
            Kind::ThematicBreak => Some(SpanKind::Rule),
            Kind::HtmlBlock { .. } => Some(SpanKind::Html),
            Kind::Item => {
                if let Some(span) = list_marker(tree, lines, id) {
                    out.push(span);
                }
                None
            }
            _ => None,
        };
        if let Some(kind) = kind {
            if let (Some(start), Some(end)) =
                (lines.byte(node.start, false), lines.byte(node.end, true))
            {
                if start < end {
                    out.push(Span { start, end, kind });
                }
            }
        }
        stack.extend(tree.children(id));
    }
}

/// A list item's marker: its bullet or number and delimiter, and its task
/// box when its first paragraph starts with one.
fn list_marker(tree: &Tree, lines: &Lines<'_>, item: NodeId) -> Option<Span> {
    let start = lines.byte(tree.nodes[item].start, false)?;
    let (line_start, line) = lines.line(tree.nodes[item].start.line)?;
    let bytes = line.as_bytes();
    let mut at = start - line_start;
    let digits = bytes[at..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    at += digits;
    match bytes.get(at) {
        Some(b'-' | b'+' | b'*') if digits == 0 => at += 1,
        Some(b'.' | b')') if digits > 0 => at += 1,
        _ => return None,
    }
    let task = tree.nodes[item]
        .first_child
        .and_then(|p| tree.nodes[p].first_child)
        .is_some_and(|c| matches!(tree.nodes[c].kind, Kind::TaskMarker { .. }));
    if task {
        let spaces = bytes[at..]
            .iter()
            .take_while(|&&b| b == b' ' || b == b'\t')
            .count();
        let boxed = &bytes[at + spaces..];
        if boxed.len() >= 3 && boxed[0] == b'[' && boxed[2] == b']' {
            at += spaces + 3;
        }
    }
    Some(Span {
        start,
        end: line_start + at,
        kind: SpanKind::ListMarker,
    })
}

/// Where each line of a block's text is in the source.
struct TextMap {
    /// For each line of the text: where it starts in the text, where in the
    /// source, and its length.
    lines: Vec<(usize, usize, usize)>,
}

impl TextMap {
    /// Byte `at` of the text as a byte of the source; the end of a line maps
    /// to the end of its source line's text.
    fn source(&self, at: usize) -> Option<usize> {
        let i = self
            .lines
            .partition_point(|&(from, _, _)| from <= at)
            .checked_sub(1)?;
        let (from, source, len) = self.lines[i];
        (at - from <= len).then_some(source + (at - from))
    }
}

/// How `text`, the text `block` handed to the inline phase, lies in the
/// source; `None` when a line of it is not where it should be.
fn text_map(tree: &Tree, lines: &Lines<'_>, block: NodeId, text: &str) -> Option<TextMap> {
    let node = &tree.nodes[block];
    let mut map = Vec::new();
    match node.kind {
        Kind::Heading { setext: false, .. } => {
            // An ATX heading's text is a piece of its line: after the `#`
            // and spaces, without the closing `#`.
            let (line_start, line) = lines.line(node.start.line)?;
            let from = node.start.col.checked_sub(1)?;
            let rest = line.get(from..)?;
            let hashes = rest.len() - rest.trim_start_matches('#').len();
            let after = &rest[hashes..];
            let at = from + hashes + (after.len() - after.trim_start_matches([' ', '\t']).len());
            let text = text.trim_end_matches('\n');
            if !line.get(at..)?.starts_with(text) {
                return None;
            }
            map.push((0, line_start + at, text.len()));
        }
        Kind::TableCell => {
            let (line_start, line) = lines.line(node.start.line)?;
            let from = node.start.col.checked_sub(1)?;
            let rest = line.get(from..)?;
            let at = from + rest.find(text.trim())?;
            if !line.get(at..)?.starts_with(text.trim_start()) {
                return None;
            }
            let lead = text.len() - text.trim_start().len();
            map.push((lead, line_start + at, text.trim_start().len()));
        }
        _ => {
            // A paragraph's (or setext heading's) lines are the ends of
            // consecutive source lines, from its first.
            let mut from = 0;
            for (i, piece) in text.split_inclusive('\n').enumerate() {
                let piece = piece.strip_suffix('\n').unwrap_or(piece);
                let (line_start, line) = lines.line(node.start.line + i)?;
                if !line.ends_with(piece) {
                    return None;
                }
                map.push((from, line_start + line.len() - piece.len(), piece.len()));
                from += piece.len() + 1;
            }
        }
    }
    Some(TextMap { lines: map })
}

#[cfg(test)]
mod tests;
