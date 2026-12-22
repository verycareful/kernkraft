// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The colours of a source file: spans of text, each with one class from a
//! fixed set, so each app keeps one table of colours whatever coloured the
//! text. Offsets are UTF-16 code units, as the editors count.

use std::time::Duration;

/// What a span of source text is, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Class {
    Keyword,
    String,
    Comment,
    Number,
    Constant,
    Function,
    Type,
    Variable,
    Property,
    Attribute,
    Tag,
    Operator,
    Punctuation,
    Escape,
    Regex,
    Heading,
    Link,
    Emphasis,
    Strong,
    Invalid,
}

impl Class {
    /// The class's name for programs, as the apps receive it (`keyword`, `string`).
    pub fn as_str(self) -> &'static str {
        match self {
            Class::Keyword => "keyword",
            Class::String => "string",
            Class::Comment => "comment",
            Class::Number => "number",
            Class::Constant => "constant",
            Class::Function => "function",
            Class::Type => "type",
            Class::Variable => "variable",
            Class::Property => "property",
            Class::Attribute => "attribute",
            Class::Tag => "tag",
            Class::Operator => "operator",
            Class::Punctuation => "punctuation",
            Class::Escape => "escape",
            Class::Regex => "regex",
            Class::Heading => "heading",
            Class::Link => "link",
            Class::Emphasis => "emphasis",
            Class::Strong => "strong",
            Class::Invalid => "invalid",
        }
    }
}

/// A coloured span: UTF-16 code units `start..end` of the text are `class`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub class: Class,
}

/// The colours of a range of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlights {
    /// The coloured spans, in order and not overlapping.
    pub spans: Vec<Span>,
    /// False when some of the range was not read and is plain for that reason: the time for one
    /// question ran out, the text is longer than [`MAX_CODE_UNITS`], or its syntax gave up on a
    /// line. When time ran out, a question about a shorter range, or the same one again, may get
    /// to the end.
    pub complete: bool,
}

/// The longest text, in UTF-16 code units, that is coloured and checked; a longer one is left
/// plain and unchecked. The first question about a document reads all of it, or all of it
/// above the asked range, which past this takes seconds on a phone.
pub const MAX_CODE_UNITS: usize = 1_000_000;

/// How long one question may work on a document. Past it, what is done so far stands: deep,
/// unbalanced nesting can take seconds. A 7,500-line file takes at most a third of it, measured
/// on a busy desktop, so only odd texts and slower machines reach it.
pub(crate) const BUDGET: Duration = Duration::from_millis(1_500);

/// A coloured byte range.
pub(crate) type Piece = (usize, usize, Class);

/// The coloured pieces of a range, and whether all of it was read.
pub(crate) type Pieces = (Vec<Piece>, bool);

/// Adds the piece `start..end`, joined to the last one when it continues it with the same
/// class.
pub(crate) fn push_piece(out: &mut Vec<Piece>, start: usize, end: usize, class: Class) {
    if start >= end {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.1 == start && last.2 == class {
            last.1 = end;
            return;
        }
    }
    out.push((start, end, class));
}

/// `pieces` as spans in UTF-16 code units, each cut to `from..to`.
pub(crate) fn cut_to_units(
    pieces: Vec<Piece>,
    text: &str,
    index: &Utf16Index,
    from: usize,
    to: usize,
) -> Vec<Span> {
    let mut out = Vec::new();
    for (start, end, class) in pieces {
        // A range end inside a surrogate pair rounds to the pair's start; the span still
        // keeps to the asked range.
        let start = index.utf16_at(text, start).max(from);
        let end = index.utf16_at(text, end).min(to);
        if start < end {
            push(&mut out, Span { start, end, class });
        }
    }
    out
}

/// Adds `span`, joined to the last one when it continues it with the same class.
fn push(out: &mut Vec<Span>, span: Span) {
    if let Some(last) = out.last_mut() {
        if last.end == span.start && last.class == span.class {
            last.end = span.end;
            return;
        }
    }
    out.push(span);
}

/// How far apart, in bytes, the places are whose UTF-16 offset [`Utf16Index`] keeps. A lookup
/// reads at most this much, and the index takes 16 bytes for each: a thirty-second of the text.
const BLOCK: usize = 512;

/// Byte offsets of a text and their UTF-16 code unit offsets. Every question is given the
/// text the index was made of.
pub(crate) struct Utf16Index {
    /// For each multiple of [`BLOCK`], the first char at or after it: its byte offset and its
    /// UTF-16 offset. Empty for ASCII text, where the two are the same.
    blocks: Vec<(usize, usize)>,
    /// The length of the text in UTF-16 code units.
    units: usize,
}

impl Utf16Index {
    pub(crate) fn new(text: &str) -> Self {
        if text.is_ascii() {
            return Self {
                blocks: Vec::new(),
                units: text.len(),
            };
        }
        let mut blocks = Vec::with_capacity(text.len() / BLOCK + 1);
        let mut units = 0;
        for (at, c) in text.char_indices() {
            if at >= blocks.len() * BLOCK {
                blocks.push((at, units));
            }
            units += c.len_utf16();
        }
        Self { blocks, units }
    }

    /// The length of the text in UTF-16 code units.
    pub(crate) fn units(&self) -> usize {
        self.units
    }

    /// The UTF-16 offset of byte offset `byte` (clamped to the text, and to the
    /// char boundary at or before it).
    pub(crate) fn utf16_at(&self, text: &str, byte: usize) -> usize {
        let byte = byte.min(text.len());
        let Some((at, units)) = self.block(|&(at, _)| at <= byte) else {
            return byte;
        };
        text[at..]
            .char_indices()
            .take_while(|(i, c)| at + i + c.len_utf8() <= byte)
            .fold(units, |units, (_, c)| units + c.len_utf16())
    }

    /// The byte offset of UTF-16 offset `units` (clamped to the text; inside a
    /// surrogate pair, the char's start).
    pub(crate) fn byte_at(&self, text: &str, units: usize) -> usize {
        let Some((at, before)) = self.block(|&(_, before)| before <= units) else {
            return units.min(text.len());
        };
        let mut before = before;
        for (i, c) in text[at..].char_indices() {
            before += c.len_utf16();
            if before > units {
                return at + i;
            }
        }
        text.len()
    }

    /// The last block for which `reached` holds, or none for ASCII text.
    fn block(&self, reached: impl Fn(&(usize, usize)) -> bool) -> Option<(usize, usize)> {
        let k = self.blocks.partition_point(reached);
        self.blocks.get(k.saturating_sub(1)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::{Utf16Index, BLOCK};

    #[test]
    fn offsets_both_ways_with_emoji_and_accents() {
        let text = "aé😀b\r\nc";
        let index = Utf16Index::new(text);
        // a=0, é=1, 😀=2..4, b=4, \r=5, \n=6, c=7 in UTF-16.
        for (byte, units) in [(0, 0), (1, 1), (3, 2), (7, 4), (8, 5), (10, 7), (11, 8)] {
            assert_eq!(index.utf16_at(text, byte), units, "byte {byte}");
            assert_eq!(index.byte_at(text, units), byte, "units {units}");
        }
        // Inside the surrogate pair: the emoji's start.
        assert_eq!(index.byte_at(text, 3), 3);
        assert_eq!(index.byte_at(text, 100), text.len());
        assert_eq!(index.units(), 8);
        assert_eq!(Utf16Index::new("abc").byte_at("abc", 2), 2);
    }

    #[test]
    fn offsets_agree_with_a_count_across_blocks() {
        let text = "x😀é中\n".repeat(BLOCK / 4);
        let index = Utf16Index::new(&text);
        let mut units = 0;
        for (byte, c) in text.char_indices() {
            assert_eq!(index.utf16_at(&text, byte), units, "byte {byte}");
            assert_eq!(index.byte_at(&text, units), byte, "units {units}");
            units += c.len_utf16();
        }
        assert_eq!(index.units(), units);
        assert_eq!(index.byte_at(&text, units), text.len());
    }
}
