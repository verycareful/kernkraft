// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The colours of a source file: spans of text, each with one class from a
//! fixed set, so each app keeps one table of colours whatever coloured the
//! text. Offsets are UTF-16 code units, as the editors count.

use crate::{legacy, sublime, tree};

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

/// The longest text, in UTF-16 code units, that [`highlight`] colours and [`crate::check`]
/// checks; a longer one is left plain and unchecked. Each call reads the whole text (or all of
/// it above the asked range), which past this takes seconds on a phone.
pub const MAX_CODE_UNITS: usize = 1_000_000;

/// The coloured spans of `text`, a file in the language `language` (a
/// [`crate::Language::id`]), that touch UTF-16 code units `from..to`, each cut
/// to that range, in order and not overlapping. Empty for a language that
/// kernkraft does not colour, and for a text longer than [`MAX_CODE_UNITS`].
pub fn highlight(language: &str, text: &str, from: usize, to: usize) -> Vec<Span> {
    if from >= to {
        return Vec::new();
    }
    if text.len() > MAX_CODE_UNITS * 3 {
        return Vec::new();
    }
    let index = Utf16Index::new(text);
    if index.utf16_at(text.len()) > MAX_CODE_UNITS {
        return Vec::new();
    }
    let byte_from = index.byte_at(from);
    let byte_to = index.byte_at(to);
    let spans = match tree::spans(language, text) {
        Some(spans) => spans,
        None => match sublime::spans(language, text, byte_to) {
            Some(spans) => spans,
            None => match legacy::spans(language, text, byte_to) {
                Some(spans) => spans,
                None => return Vec::new(),
            },
        },
    };
    let mut out = Vec::new();
    for (start, end, class) in spans {
        if end <= byte_from || start >= byte_to {
            continue;
        }
        // A range end inside a surrogate pair rounds to the pair's start; the span still
        // keeps to the asked range.
        let start = index.utf16_at(start.max(byte_from)).max(from);
        let end = index.utf16_at(end.min(byte_to)).min(to);
        if start < end {
            push(&mut out, Span { start, end, class });
        }
    }
    out
}

/// Adds `span`, joined to the last one when it continues it with the same class.
pub(crate) fn push(out: &mut Vec<Span>, span: Span) {
    if let Some(last) = out.last_mut() {
        if last.end == span.start && last.class == span.class {
            last.end = span.end;
            return;
        }
    }
    out.push(span);
}

/// Byte offsets of a text and their UTF-16 code unit offsets.
pub(crate) struct Utf16Index<'t> {
    text: &'t str,
    /// For each char boundary that starts a non-ASCII char, from the first one
    /// on: its byte offset and the UTF-16 offset before it. Empty for ASCII text.
    marks: Vec<(usize, usize)>,
}

impl<'t> Utf16Index<'t> {
    pub(crate) fn new(text: &'t str) -> Self {
        let mut marks = Vec::new();
        if !text.is_ascii() {
            let mut units = 0;
            for (at, c) in text.char_indices() {
                if !c.is_ascii() {
                    marks.push((at, units));
                }
                units += c.len_utf16();
            }
        }
        Self { text, marks }
    }

    /// The UTF-16 offset of byte offset `byte` (clamped to the text, and to the
    /// char boundary at or before it).
    pub(crate) fn utf16_at(&self, byte: usize) -> usize {
        let mut byte = byte.min(self.text.len());
        while !self.text.is_char_boundary(byte) {
            byte -= 1;
        }
        // The last non-ASCII char starting before `byte`; ASCII after it counts one unit a byte.
        match self.marks.partition_point(|&(at, _)| at < byte) {
            0 => byte,
            k => {
                let (at, units) = self.marks[k - 1];
                let c = self.text[at..].chars().next().map_or(1, char::len_utf16);
                let width = self.text[at..].chars().next().map_or(1, char::len_utf8);
                units + c + (byte - at - width)
            }
        }
    }

    /// The byte offset of UTF-16 offset `units` (clamped to the text; inside a
    /// surrogate pair, the char's start).
    pub(crate) fn byte_at(&self, units: usize) -> usize {
        match self.marks.partition_point(|&(_, u)| u < units) {
            0 => units.min(self.marks.first().map_or(self.text.len(), |m| m.0)),
            k => {
                let (at, before) = self.marks[k - 1];
                let c = self.text[at..].chars().next();
                let width16 = c.map_or(1, char::len_utf16);
                let width8 = c.map_or(1, char::len_utf8);
                if units < before + width16 {
                    at
                } else {
                    let limit = self.marks.get(k).map_or(self.text.len(), |m| m.0);
                    (at + width8 + (units - before - width16)).min(limit)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Utf16Index;

    #[test]
    fn offsets_both_ways_with_emoji_and_accents() {
        let text = "aé😀b\r\nc";
        let index = Utf16Index::new(text);
        // a=0, é=1, 😀=2..4, b=4, \r=5, \n=6, c=7 in UTF-16.
        for (byte, units) in [(0, 0), (1, 1), (3, 2), (7, 4), (8, 5), (10, 7), (11, 8)] {
            assert_eq!(index.utf16_at(byte), units, "byte {byte}");
            assert_eq!(index.byte_at(units), byte, "units {units}");
        }
        // Inside the surrogate pair: the emoji's start.
        assert_eq!(index.byte_at(3), 3);
        assert_eq!(index.byte_at(100), text.len());
        assert_eq!(Utf16Index::new("abc").byte_at(2), 2);
    }
}
