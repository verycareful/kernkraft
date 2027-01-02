// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text frames and ranges. As in PowerPoint, a body's text is its paragraphs
//! joined by paragraph marks (`vbCr`), a line break within one being `Chr(11)`,
//! and characters count in UTF-16 units from 1.

use kernkraft_pptx::{
    Alignment, ColourChoice, Op, ParagraphChange, RunStyle, State, TextPosition, TextRange,
};

use crate::host::{HostArg, HostError, HostValue};

use super::args::{self, long, single, tri};
use super::constants::THEME_COLOURS;
use super::{out_of_range, DeckHost, Desk, Painted, Place, Ref, Span};

/// `msoTriStateMixed` and `ppAlignmentMixed`.
const MIXED: i32 = -2;
/// `msoTriStateToggle`.
const TOGGLE: i32 = -3;

/// A body's text as VBA counts it.
struct Body {
    paragraphs: Vec<String>,
}

/// Where a span lies: its ends as the deck counts places, and as VBA counts
/// characters from 0.
struct Found {
    from: TextPosition,
    to: TextPosition,
    start: usize,
    end: usize,
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The byte offset of the UTF-16 offset `at` in `text`.
fn bytes_at(text: &str, at: usize) -> usize {
    let mut seen = 0;
    for (byte, c) in text.char_indices() {
        if seen >= at {
            return byte;
        }
        seen += c.len_utf16();
    }
    text.len()
}

impl Body {
    fn whole(&self) -> String {
        self.paragraphs.join("\r")
    }

    fn length(&self) -> usize {
        let marks = self.paragraphs.len().saturating_sub(1);
        self.paragraphs.iter().map(|p| units(p)).sum::<usize>() + marks
    }

    /// The place `at` UTF-16 units into the text.
    fn position(&self, at: usize) -> TextPosition {
        let mut left = at;
        for (paragraph, text) in self.paragraphs.iter().enumerate() {
            let length = units(text);
            if left <= length {
                return TextPosition {
                    paragraph,
                    offset: bytes_at(text, left),
                };
            }
            left -= length + 1;
        }
        let paragraph = self.paragraphs.len().saturating_sub(1);
        TextPosition {
            paragraph,
            offset: self.paragraphs.get(paragraph).map_or(0, String::len),
        }
    }

    /// Characters before the paragraph at `index`.
    fn before(&self, index: usize) -> usize {
        self.paragraphs
            .iter()
            .take(index)
            .map(|p| units(p) + 1)
            .sum()
    }

    fn find(&self, span: Span) -> Found {
        let length = self.length();
        let (start, end) = match span {
            Span::Whole => (0, length),
            Span::Paragraphs { first, count } => {
                let all = self.paragraphs.len();
                if first > all || count == 0 {
                    (length, length)
                } else {
                    let last = (first - 1).saturating_add(count).min(all) - 1;
                    // Without the paragraph mark after the last one.
                    (
                        self.before(first - 1),
                        self.before(last) + units(&self.paragraphs[last]),
                    )
                }
            }
            Span::Characters {
                start,
                length: count,
            } => {
                let from = start.saturating_sub(1).min(length);
                (from, from.saturating_add(count).min(length))
            }
        };
        Found {
            from: self.position(start),
            to: self.position(end),
            start,
            end,
        }
    }
}

/// The units of `text` from `start` to `end`.
fn between(text: &str, start: usize, end: usize) -> &str {
    &text[bytes_at(text, start)..bytes_at(text, end)]
}

/// Text as the deck takes it: `"\n"` ends a paragraph.
fn typed(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Where `wanted` first stands in `text`, in UTF-16 units, without regard to
/// case unless `case` says so.
fn search(text: &str, wanted: &str, case: bool) -> Option<usize> {
    let fold = |c: char| {
        if case {
            c
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    let text: Vec<char> = text.chars().collect();
    let wanted: Vec<char> = wanted.chars().map(fold).collect();
    if wanted.is_empty() {
        return None;
    }
    let at = text
        .windows(wanted.len())
        .position(|w| w.iter().map(|&c| fold(c)).eq(wanted.iter().copied()))?;
    Some(text[..at].iter().map(|c| c.len_utf16()).sum())
}

impl<D: Desk> DeckHost<'_, D> {
    fn body(&mut self, place: Place) -> Result<Body, HostError> {
        let paragraphs = self.read(|deck| deck.paragraphs(place.target()))?;
        Ok(Body { paragraphs })
    }

    fn found(&mut self, place: Place, span: Span) -> Result<(Body, Found), HostError> {
        let body = self.body(place)?;
        let found = body.find(span);
        Ok((body, found))
    }

    pub(super) fn text_range(&mut self, place: Place, span: Span) -> Result<TextRange, HostError> {
        let (_, found) = self.found(place, span)?;
        Ok(TextRange {
            target: place.target(),
            from: found.from,
            to: found.to,
        })
    }

    fn span_text(&mut self, place: Place, span: Span) -> Result<String, HostError> {
        let (body, found) = self.found(place, span)?;
        Ok(between(&body.whole(), found.start, found.end).to_owned())
    }

    /// Writes `text` over the characters from `start` to `end`.
    fn replace(
        &mut self,
        place: Place,
        start: usize,
        end: usize,
        text: &str,
    ) -> Result<(), HostError> {
        let body = self.body(place)?;
        let range = TextRange {
            target: place.target(),
            from: body.position(start),
            to: body.position(end),
        };
        let text = typed(text);
        if text.is_empty() {
            if start == end {
                return Ok(());
            }
            self.apply(Op::DeleteText { range })?;
        } else {
            self.apply(Op::InsertText {
                range,
                text,
                style: RunStyle::default(),
            })?;
        }
        Ok(())
    }

    /// A range of the characters just written at `start`.
    fn written(&mut self, place: Place, start: usize, text: &str) -> Result<HostValue, HostError> {
        let length = units(&typed(text));
        self.object(Ref::Range(
            place,
            Span::Characters {
                start: start + 1,
                length,
            },
        ))
    }

    pub(super) fn frame_member(
        &mut self,
        place: Place,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        match member {
            "textrange" => {
                let range = Ref::Range(place, Span::Whole);
                if args.is_empty() {
                    self.object(range)
                } else {
                    self.member(range, "", args)
                }
            }
            "hastext" => Ok(tri(self.body(place)?.length() > 0)),
            "deletetext" => {
                let length = self.body(place)?.length();
                self.replace(place, 0, length, "")?;
                Ok(HostValue::Empty)
            }
            _ => Err(HostError::no_member()),
        }
    }

    pub(super) fn range_member(
        &mut self,
        place: Place,
        span: Span,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        match member {
            "text" => Ok(HostValue::String(self.span_text(place, span)?)),
            "" if args.is_empty() => Ok(HostValue::String(self.span_text(place, span)?)),
            "length" => {
                let (_, found) = self.found(place, span)?;
                Ok(long(found.end - found.start))
            }
            "start" => {
                let (_, found) = self.found(place, span)?;
                Ok(long(found.start + 1))
            }
            "font" => self.object(Ref::Font(place, span)),
            "paragraphformat" => self.object(Ref::Paragraph(place, span)),
            "paragraphs" | "characters" => {
                let [first, count] = args::bind(args, ["start", "length"])?;
                let body = self.body(place)?;
                let all = match member {
                    "paragraphs" => body.paragraphs.len(),
                    _ => body.length(),
                };
                let (first, count) = match first {
                    Some(first) => (
                        args::index(&first)?,
                        count.map_or(Ok(1), |c| args::index(&c))?,
                    ),
                    None => (1, all),
                };
                let span = if member == "paragraphs" {
                    Span::Paragraphs { first, count }
                } else {
                    Span::Characters {
                        start: first,
                        length: count,
                    }
                };
                self.object(Ref::Range(place, span))
            }
            "insertafter" | "insertbefore" => {
                let text = args::one(args, "newtext").and_then(|v| args::text(&v))?;
                let (_, found) = self.found(place, span)?;
                let at = if member == "insertafter" {
                    found.end
                } else {
                    found.start
                };
                self.replace(place, at, at, &text)?;
                self.written(place, at, &text)
            }
            "delete" => {
                let (_, found) = self.found(place, span)?;
                self.replace(place, found.start, found.end, "")?;
                Ok(HostValue::Empty)
            }
            "find" => {
                let [wanted, after, case, whole] =
                    args::bind(args, ["findwhat", "after", "matchcase", "wholewords"])?;
                let wanted = args::text(&args::required(wanted)?)?;
                let case = case.map_or(Ok(false), |c| args::truth(&c))?;
                if whole.map_or(Ok(false), |w| args::truth(&w))? {
                    return Err(out_of_range("WholeWords"));
                }
                let after = after.map_or(Ok(0), |a| args::integer(&a))?;
                let after = usize::try_from(after).map_err(|_| out_of_range(after))?;
                match self.locate(place, span, &wanted, case, after)? {
                    Some(at) => self.written(place, at, &wanted),
                    None => Ok(HostValue::Nothing),
                }
            }
            "replace" => {
                let [wanted, with, after, case, whole] = args::bind(
                    args,
                    [
                        "findwhat",
                        "replacewhat",
                        "after",
                        "matchcase",
                        "wholewords",
                    ],
                )?;
                let wanted = args::text(&args::required(wanted)?)?;
                let with = args::text(&args::required(with)?)?;
                let case = case.map_or(Ok(false), |c| args::truth(&c))?;
                if whole.map_or(Ok(false), |w| args::truth(&w))? {
                    return Err(out_of_range("WholeWords"));
                }
                let after = after.map_or(Ok(0), |a| args::integer(&a))?;
                let after = usize::try_from(after).map_err(|_| out_of_range(after))?;
                match self.locate(place, span, &wanted, case, after)? {
                    Some(at) => {
                        // As searched for: CR LF is one character there.
                        self.replace(place, at, at + units(&typed(&wanted)), &with)?;
                        self.written(place, at, &with)
                    }
                    None => Ok(HostValue::Nothing),
                }
            }
            _ => Err(HostError::no_member()),
        }
    }

    /// Where `wanted` stands in the span, after its character `after`, in the
    /// units of the whole text.
    fn locate(
        &mut self,
        place: Place,
        span: Span,
        wanted: &str,
        case: bool,
        after: usize,
    ) -> Result<Option<usize>, HostError> {
        let (body, found) = self.found(place, span)?;
        let from = found.start.saturating_add(after).min(found.end);
        let text = body.whole();
        Ok(search(
            between(&text, from, found.end),
            &typed(wanted).replace('\n', "\r"),
            case,
        )
        .map(|at| from + at))
    }

    pub(super) fn set_range(
        &mut self,
        place: Place,
        span: Span,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        if !matches!(member, "text" | "") {
            return Err(HostError::no_member());
        }
        let text = args::text(&value)?;
        let (_, found) = self.found(place, span)?;
        self.replace(place, found.start, found.end, &text)
    }

    pub(super) fn font_member(
        &mut self,
        place: Place,
        span: Span,
        member: &str,
    ) -> Result<HostValue, HostError> {
        if member == "color" {
            return self.object(Ref::Colour(Painted::Text(place, span)));
        }
        let range = self.text_range(place, span)?;
        let style = self.read(|deck| deck.selection_style(range))?;
        let tri_state = |state: State| {
            HostValue::Long(match state {
                State::On => -1,
                State::Off => 0,
                State::Mixed => MIXED,
            })
        };
        Ok(match member {
            "bold" => tri_state(style.bold),
            "italic" => tri_state(style.italic),
            "underline" => tri_state(style.underline),
            "size" | "name" => {
                // Where it differs, what the first character has.
                let first = TextRange {
                    to: range.from,
                    ..range
                };
                let (size, typeface) = match (style.size, &style.typeface) {
                    (Some(size), Some(typeface)) => (Some(size), Some(typeface.clone())),
                    _ => {
                        let start = self.read(|deck| deck.selection_style(first))?;
                        (
                            style.size.or(start.size),
                            style.typeface.clone().or(start.typeface),
                        )
                    }
                };
                if member == "size" {
                    single(size.ok_or_else(|| out_of_range("the size of mixed text"))?)
                } else {
                    HostValue::String(typeface.unwrap_or_default())
                }
            }
            _ => return Err(HostError::no_member()),
        })
    }

    fn restyle(&mut self, place: Place, span: Span, style: RunStyle) -> Result<(), HostError> {
        let range = self.text_range(place, span)?;
        self.apply(Op::SetRunStyle { range, style })?;
        Ok(())
    }

    pub(super) fn set_font(
        &mut self,
        place: Place,
        span: Span,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        let mut style = RunStyle::default();
        match member {
            "bold" | "italic" | "underline" => {
                let on = if args::integer(&value)? == TOGGLE {
                    let range = self.text_range(place, span)?;
                    let now = self.read(|deck| deck.selection_style(range))?;
                    let state = match member {
                        "bold" => now.bold,
                        "italic" => now.italic,
                        _ => now.underline,
                    };
                    state != State::On
                } else {
                    args::truth(&value)?
                };
                match member {
                    "bold" => style.bold = Some(on),
                    "italic" => style.italic = Some(on),
                    _ => style.underline = Some(on),
                }
            }
            "size" => style.size = Some(args::number(&value)?),
            "name" => style.typeface = Some(args::text(&value)?),
            "color" => return self.set_colour(Painted::Text(place, span), "rgb", value),
            _ => return Err(HostError::no_member()),
        }
        self.restyle(place, span, style)
    }

    pub(super) fn colour_text(
        &mut self,
        place: Place,
        span: Span,
        colour: ColourChoice,
    ) -> Result<(), HostError> {
        self.restyle(
            place,
            span,
            RunStyle {
                colour: Some(colour),
                ..RunStyle::default()
            },
        )
    }

    /// The colour the span's first character is painted in, as `0xRRGGBB`
    /// with its theme name.
    pub(super) fn text_colour_of(
        &mut self,
        place: Place,
        span: Span,
    ) -> Result<(u32, Option<&'static str>), HostError> {
        let range = self.text_range(place, span)?;
        self.read(|deck| deck.text_colour(range.target, range.from))?
            .map(|c| (c.rgb, c.theme))
            .ok_or_else(|| out_of_range("the colour of text without one"))
    }

    pub(super) fn paragraph_member(
        &mut self,
        place: Place,
        span: Span,
        member: &str,
    ) -> Result<HostValue, HostError> {
        match member {
            "alignment" => {
                let range = self.text_range(place, span)?;
                let style = self.read(|deck| deck.selection_style(range))?;
                Ok(HostValue::Long(match style.align {
                    Some(Alignment::Left) => 1,
                    Some(Alignment::Center) => 2,
                    Some(Alignment::Right) => 3,
                    Some(Alignment::Justify) => 4,
                    Some(Alignment::Distributed) => 5,
                    None => MIXED,
                }))
            }
            _ => Err(HostError::no_member()),
        }
    }

    pub(super) fn set_paragraph(
        &mut self,
        place: Place,
        span: Span,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        if member != "alignment" {
            return Err(HostError::no_member());
        }
        let align = match args::integer(&value)? {
            1 => Alignment::Left,
            2 => Alignment::Center,
            3 => Alignment::Right,
            4 => Alignment::Justify,
            5 => Alignment::Distributed,
            other => return Err(out_of_range(other)),
        };
        let range = self.text_range(place, span)?;
        self.apply(Op::SetParagraphStyle {
            range,
            change: ParagraphChange {
                align: Some(align),
                ..ParagraphChange::default()
            },
        })?;
        Ok(())
    }

    /// `MsoThemeColorIndex` of a theme colour's name, 0 for none.
    pub(super) fn theme_index(theme: Option<&str>) -> HostValue {
        HostValue::Long(
            theme
                .and_then(|name| THEME_COLOURS.iter().find(|(_, _, t)| *t == name))
                .map_or(0, |(_, index, _)| *index),
        )
    }
}
