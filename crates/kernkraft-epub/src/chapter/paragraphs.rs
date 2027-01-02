// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Enter and Backspace: a block's element made into two, or a block joined to
//! the one before it. As with typing, only the source around the place
//! changes: the inline elements that are open there are closed and opened
//! again, and nothing else is written out.

use std::collections::BTreeMap;

use super::{is_block, visible, BlockKind, Chapter, Segment};
use crate::markup::{self, Change, Id, Kind, CDATA_END, CDATA_START};
use crate::{Caret, EpubError};

/// Elements that only carry or break text, which an emptied paragraph can
/// lose with itself.
const INLINE_TEXT: [&str; 14] = [
    "a", "b", "big", "br", "code", "em", "font", "i", "small", "span", "strong", "sub", "sup", "u",
];

/// Elements that hold one item each, so that two of them are two items.
const ITEMS: [&str; 3] = ["li", "dt", "dd"];
const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
/// Elements that hold text and may hold paragraphs (XHTML flow content), so
/// text standing in one is split into paragraphs inside it.
const CONTAINERS: [&str; 16] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "caption",
    "details",
    "dialog",
    "div",
    "figcaption",
    "figure",
    "footer",
    "header",
    "main",
    "nav",
    "section",
];
/// The cells of a table, which are containers too.
const CELLS: [&str; 2] = ["td", "th"];
/// An annotation and what it annotates, which a split would part.
const RUBY: [&str; 5] = ["ruby", "rt", "rp", "rb", "rtc"];
/// What a joined element's content keeps of its own, so that links to it
/// still arrive and its language and direction hold.
const KEPT_ATTRIBUTES: [&str; 4] = ["id", "lang", "xml:lang", "dir"];

/// What a change to the blocks made: the new source, and where the caret
/// belongs in it.
pub(crate) struct Restructured {
    pub bytes: Vec<u8>,
    pub caret: Caret,
}

/// A block as it is found in a chapter read from its current source: the
/// element it lies in, and its text, unless it holds none.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Found {
    pub owner: Id,
    pub segment: Option<usize>,
}

fn is_paragraph_like(name: &str) -> bool {
    name == "p" || HEADINGS.contains(&name) || ITEMS.contains(&name)
}

fn is_container(name: &str) -> bool {
    CONTAINERS.contains(&name) || CELLS.contains(&name)
}

impl Chapter {
    /// Where the block at `block` of this chapter stands in `current`, which
    /// is this chapter with `edits` written and read again. Blocks are told
    /// apart by their element, whose start moves only by what the edits put
    /// before it.
    pub fn locate(
        &self,
        edits: &BTreeMap<usize, String>,
        block: usize,
        current: &Chapter,
    ) -> Result<Found, EpubError> {
        let segment = self.segments.get(block).filter(|s| s.holds_text());
        let segment = segment.ok_or(EpubError::NoBlock(block))?;
        let text = |at: usize| {
            visible(
                &edits
                    .get(&at)
                    .cloned()
                    .unwrap_or_else(|| self.segments[at].text()),
            )
        };
        let start = self.markup.node(segment.owner).span.start;
        let mut moved = start;
        for change in self.edit_changes(edits)? {
            if change.span.end <= start {
                moved = moved + change.text.len() - change.span.len();
            }
        }
        let owner = current
            .markup
            .elements()
            .find(|&e| current.markup.node(e).span.start == moved)
            .ok_or(EpubError::NoBlock(block))?;
        let mut here = current
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.owner == owner && s.holds_text());
        let segment = if text(block).is_empty() {
            here.find(|(_, s)| visible(&s.text()).is_empty())
        } else {
            // One element can hold several stretches of text, with blocks
            // between them: the block is the same one of them as before.
            let before = (0..block)
                .filter(|&at| {
                    let other = &self.segments[at];
                    other.owner == segment.owner && other.holds_text() && !text(at).is_empty()
                })
                .count();
            here.filter(|(_, s)| !visible(&s.text()).is_empty())
                .nth(before)
        };
        Ok(Found {
            owner,
            segment: segment.map(|(at, _)| at),
        })
    }

    /// Splits `found` at byte `at` of its text.
    pub fn split(&self, found: Found, at: usize) -> Result<Restructured, EpubError> {
        let owner = found.owner;
        let name = self.markup.name(owner);
        let segment = found.segment.map(|s| &self.segments[s]);
        let text = segment.map(Segment::text).unwrap_or_default();
        let place = self.token_at(segment, at)?;
        let (start, end) = self.markup.tags(owner);
        let self_closed = end.is_none() && self.markup.source[start.clone()].ends_with("/>");
        if end.is_none() && !self_closed {
            return Err(self.no_place());
        }
        let prefix = self.markup.prefix(owner);
        let paragraph = format!("<{prefix}p>");
        let paragraph_end = format!("</{prefix}p>");
        let line = format!("<{prefix}br/>");

        let mut changes = Vec::new();
        // Where the element the caret goes to starts, in the new source.
        let caret_at;
        if is_paragraph_like(&name) {
            let (open, close) = self.copy_of(owner);
            let blank = if HEADINGS.contains(&name.as_str()) {
                format!("{paragraph}{line}{paragraph_end}")
            } else {
                format!("{open}{line}{close}")
            };
            let after = self.markup.node(owner).span.end;
            if text.is_empty() {
                // The block left behind shows as a line too.
                if self_closed {
                    changes.push(Change {
                        span: start.end - 2..start.end,
                        text: format!(">{line}{close}"),
                    });
                } else if self.markup.descendants(owner, "br").next().is_none() {
                    changes.push(Change::insert(start.end, line.clone()));
                }
                changes.push(Change::insert(after, blank));
                caret_at = after + changes[..changes.len() - 1].iter().fold(0, grown);
            } else if at == 0 {
                caret_at = start.start + blank.len();
                changes.push(Change::insert(start.start, blank));
            } else if at == text.len() {
                caret_at = after;
                changes.push(Change::insert(after, blank));
            } else {
                let (point, cdata, closing, opening) = self.part(owner, segment, place)?;
                let bridge = format!("{closing}{close}");
                let cut = if cdata { CDATA_END.len() } else { 0 };
                caret_at = point + cut + bridge.len();
                changes.push(Change::insert(
                    point,
                    in_cdata(format!("{bridge}{open}{opening}"), cdata),
                ));
            }
        } else if is_container(&name) {
            let holds_blocks = self.markup.elements().any(|e| {
                let inner = self.markup.name(e);
                e != owner
                    && (is_block(&inner) || inner == "hr")
                    && self.markup.ancestors(e).any(|a| a == owner)
            });
            let Some(end) = end.filter(|_| !holds_blocks) else {
                return Err(EpubError::Refused(
                    "text standing between other blocks cannot be split",
                ));
            };
            let blank = format!("{paragraph}{line}{paragraph_end}");
            if text.is_empty() {
                caret_at = start.end + blank.len();
                changes.push(Change::insert(start.end, format!("{blank}{blank}")));
            } else if at == 0 {
                caret_at = start.end + blank.len();
                changes.push(Change::insert(start.end, format!("{blank}{paragraph}")));
                changes.push(Change::insert(end.start, paragraph_end));
            } else if at == text.len() {
                caret_at = end.start + paragraph.len() + paragraph_end.len();
                changes.push(Change::insert(start.end, paragraph));
                changes.push(Change::insert(end.start, format!("{paragraph_end}{blank}")));
            } else {
                let (point, cdata, closing, opening) = self.part(owner, segment, place)?;
                let bridge = format!("{closing}{paragraph_end}");
                let cut = if cdata { CDATA_END.len() } else { 0 };
                caret_at = point + paragraph.len() + cut + bridge.len();
                changes.push(Change::insert(start.end, paragraph.clone()));
                changes.push(Change::insert(
                    point,
                    in_cdata(format!("{bridge}{paragraph}{opening}"), cdata),
                ));
                changes.push(Change::insert(end.start, paragraph_end));
            }
        } else {
            return Err(EpubError::Refused("this kind of block cannot be split"));
        }

        let mut expected = self.shown_texts();
        if let Some(segment) = found.segment {
            let halves = [visible(&text[..at]), visible(&text[at..])];
            let position = self.shown_before(segment);
            if !text.is_empty() {
                expected.splice(
                    position..=position,
                    halves.into_iter().filter(|h| !h.is_empty()),
                );
            }
        }
        self.restructured(changes, &expected, caret_at, |_| 0)
    }

    /// Joins `second` to `first`, the block before it.
    pub fn join(&self, first: Found, second: Found) -> Result<Restructured, EpubError> {
        if first.owner == second.owner {
            return Err(EpubError::Refused(
                "text standing between other blocks cannot be joined",
            ));
        }
        let cell = |id: Id| {
            self.markup
                .ancestors(id)
                .find(|&a| CELLS.contains(&self.markup.name(a).as_str()))
        };
        if cell(first.owner) != cell(second.owner) {
            return Err(EpubError::Refused("blocks of different cells stay apart"));
        }
        let text = |found: Found| {
            found
                .segment
                .map(|s| self.segments[s].text())
                .unwrap_or_default()
        };
        let (before, after) = (text(first), text(second));
        let mut expected = self.shown_texts();
        let start = |id: Id| self.markup.node(id).span.start;

        if visible(&after).is_empty() {
            self.holds_only_text(second.owner)?;
            let removed = self.removal(second.owner)?;
            let caret_at = start(first.owner);
            let length = before.len();
            return self.restructured(vec![removed], &expected, caret_at, |_| length);
        }
        if visible(&before).is_empty() {
            self.holds_only_text(first.owner)?;
            let removed = self.removal(first.owner)?;
            let caret_at = start(second.owner) - removed.span.len();
            return self.restructured(vec![removed], &expected, caret_at, |_| 0);
        }

        for found in [first, second] {
            let name = self.markup.name(found.owner);
            let joinable = is_paragraph_like(&name) || name == "div";
            let nested = self
                .markup
                .elements()
                .filter(|&e| e != found.owner)
                .filter(|&e| is_block(&self.markup.name(e)))
                .any(|e| self.markup.ancestors(e).any(|a| a == found.owner));
            let preformatted = found
                .segment
                .is_some_and(|s| self.segments[s].kind == BlockKind::Preformatted);
            if !joinable || nested || preformatted {
                return Err(EpubError::Refused("these blocks cannot be joined"));
            }
        }
        let (first_end, second_tags) = match (
            self.markup.tags(first.owner).1,
            self.markup.tags(second.owner),
        ) {
            (Some(first_end), (start, Some(end))) => (first_end, (start, end)),
            _ => return Err(self.no_place()),
        };
        let (second_start, second_end) = second_tags;
        let content = &self.markup.source[second_start.end..second_end.start];
        let kept: String = KEPT_ATTRIBUTES
            .iter()
            .filter_map(|&name| {
                let value = self.markup.attr(second.owner, name)?;
                Some(format!(" {name}=\"{}\"", markup::escape(value)))
            })
            .collect();
        let moved = match kept.is_empty() {
            true => content.to_owned(),
            false => {
                let prefix = self.markup.prefix(second.owner);
                format!("<{prefix}span{kept}>{content}</{prefix}span>")
            }
        };
        let removed = self.removal(second.owner)?;
        if removed.span.start < first_end.end {
            return Err(self.no_place());
        }

        let (at, then) = (first.segment, second.segment);
        if let (Some(at), Some(then)) = (at, then) {
            let position = self.shown_before(at);
            expected.splice(
                position..=self.shown_before(then),
                [format!("{}{}", visible(&before), visible(&after))],
            );
        }
        let changes = vec![Change::insert(first_end.start, moved), removed];
        let typed = after.len();
        self.restructured(changes, &expected, start(first.owner), |joined: &str| {
            joined.len().saturating_sub(typed)
        })
    }

    /// Refuses where removing `owner` would also remove something a reader
    /// sees or a link leads to: a picture, a table, an anchor.
    fn holds_only_text(&self, owner: Id) -> Result<(), EpubError> {
        let markup = &self.markup;
        let inside = markup
            .elements()
            .filter(|&e| markup.ancestors(e).any(|a| a == owner));
        let lost = std::iter::once(owner).chain(inside).any(|e| {
            markup.attr(e, "id").is_some()
                || markup.attr(e, "name").is_some()
                || (e != owner && !INLINE_TEXT.contains(&markup.name(e).as_str()))
        });
        if lost {
            return Err(EpubError::Refused(
                "the emptied paragraph holds more than text",
            ));
        }
        Ok(())
    }

    /// The change that takes a block's element out, with the list it leaves
    /// empty.
    fn removal(&self, owner: Id) -> Result<Change, EpubError> {
        let name = self.markup.name(owner);
        if !is_paragraph_like(&name) && name != "div" {
            return Err(EpubError::Refused("this kind of block cannot be taken out"));
        }
        let markup = &self.markup;
        let list = markup.node(owner).parent.filter(|&parent| {
            matches!(markup.name(parent).as_str(), "ul" | "ol" | "dl")
                && markup
                    .node(parent)
                    .children
                    .iter()
                    .all(|&c| c == owner || !markup.is_element(c))
        });
        Ok(Change {
            span: markup.line_span(list.unwrap_or(owner)),
            text: String::new(),
        })
    }

    /// The index of the token that starts at byte `at`, or the number of
    /// tokens for the end of the text.
    fn token_at(&self, segment: Option<&Segment>, at: usize) -> Result<usize, EpubError> {
        let mut byte = 0;
        let tokens = segment.map(|s| s.tokens.as_slice()).unwrap_or_default();
        for (index, token) in tokens.iter().enumerate() {
            if byte == at {
                return Ok(index);
            }
            byte += token.key.len();
        }
        match byte == at {
            true => Ok(tokens.len()),
            false => Err(EpubError::BadValue(format!("the place {at}"))),
        }
    }

    /// Where the text before the token at `place` can be parted from what
    /// follows: the source position, whether it lies in a CDATA section, and
    /// the tags that close and open again the elements open there.
    fn part(
        &self,
        owner: Id,
        segment: Option<&Segment>,
        place: usize,
    ) -> Result<(usize, bool, String, String), EpubError> {
        let piece = segment
            .and_then(|s| s.tokens.get(place.checked_sub(1)?))
            .and_then(|t| t.pieces.last())
            .ok_or_else(|| self.no_place())?;
        let inside: Vec<Id> = self
            .markup
            .ancestors(piece.parent)
            .take_while(|&a| a != owner)
            .collect();
        if inside
            .iter()
            .any(|&e| RUBY.contains(&self.markup.name(e).as_str()))
        {
            return Err(EpubError::Refused("a ruby annotation cannot be split"));
        }
        // Elements that end right here end in the first half.
        let mut point = piece.to;
        let mut ended = 0;
        for &element in &inside {
            match self.markup.tags(element).1 {
                Some(end) if end.start == point && !piece.cdata => {
                    point = end.end;
                    ended += 1;
                }
                _ => break,
            }
        }
        let open = &inside[ended..];
        let closing = open.iter().map(|&e| self.end_tag_of(e)).collect();
        let opening = open.iter().rev().map(|&e| self.start_tag_of(e)).collect();
        Ok((point, piece.cdata, closing, opening))
    }

    /// A start and end tag that make another element like `owner`: the same
    /// name and attributes, but for what belongs to the one element.
    fn copy_of(&self, owner: Id) -> (String, String) {
        let tag = self.start_tag_of(owner);
        let tag = markup::without_attribute(&tag, "value");
        let open = match tag.strip_suffix("/>") {
            Some(open) => format!("{}>", open.trim_end()),
            None => tag,
        };
        (open, self.end_tag_of(owner))
    }

    fn no_place(&self) -> EpubError {
        EpubError::NoPlace {
            entry: self.entry.clone(),
        }
    }

    /// The text of every block that has any, without what layout decides.
    fn shown_texts(&self) -> Vec<String> {
        self.segments
            .iter()
            .filter(|s| s.holds_text())
            .map(|s| visible(&s.text()))
            .filter(|t| !t.is_empty())
            .collect()
    }

    /// How many blocks with text stand before the block at `segment`.
    fn shown_before(&self, segment: usize) -> usize {
        self.segments[..segment]
            .iter()
            .filter(|s| s.holds_text() && !visible(&s.text()).is_empty())
            .count()
    }

    /// The source with `changes`, refused where it would not read as
    /// `expected`. The caret goes to the block of the element that starts at
    /// `caret_at`, at the byte `offset` gives for its text.
    fn restructured(
        &self,
        changes: Vec<Change>,
        expected: &[String],
        caret_at: usize,
        offset: impl FnOnce(&str) -> usize,
    ) -> Result<Restructured, EpubError> {
        if !self.lossless {
            return Err(EpubError::Encoding {
                entry: self.entry.clone(),
            });
        }
        let out = markup::splice(&self.markup.source, changes).ok_or_else(|| self.no_place())?;
        let bytes = self.decoded.encode(&out).ok_or_else(|| self.no_place())?;
        let result = Chapter::read(&bytes, out.len(), &self.entry)?;
        if result.shown_texts() != expected {
            return Err(self.no_place());
        }
        let block = result
            .segments
            .iter()
            .position(|s| {
                let node = result.markup.node(s.owner);
                matches!(node.kind, Kind::Element { .. }) && node.span.start == caret_at
            })
            .ok_or_else(|| self.no_place())?;
        let caret = Caret {
            block,
            offset: offset(&result.segments[block].text()),
        };
        Ok(Restructured { bytes, caret })
    }
}

/// `length` with what `change` adds to the source.
fn grown(length: usize, change: &Change) -> usize {
    length + change.text.len() - change.span.len()
}

/// `markup` for a place inside a CDATA section, which is left and entered
/// again around it.
fn in_cdata(markup: String, cdata: bool) -> String {
    match cdata {
        true => format!("{CDATA_END}{markup}{CDATA_START}"),
        false => markup,
    }
}
