// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The paragraphs of a text frame and how they are set, in the terms of
//! DrawingML text (ECMA-376 Part 1, 21.1.2). Lengths are in points.

use std::ops::Range;

use unicode_bidi::{BidiInfo, Level};

use crate::bidi::visual_runs;
use crate::breaking::{fits, Breaks};
use crate::bullet::{self, Bullet, BulletKind, BulletSize};
use crate::cjk::has_cjk;
use crate::fonts::FontSet;
use crate::items::{Shaped, Shown, Text};
use crate::line::{Glyph, Line, PictureBullet, Rect, TextLayout};
use crate::line_break::{HARD_BREAKS, SOFT_HYPHEN};
use crate::tabs::{Stops, Tab};
use crate::TypesetError;

/// The family and style a run asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontSpec {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
}

/// Whether letters are set as capitals (`cap`, ECMA-376-1 20.1.10.64).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Caps {
    #[default]
    None,
    All,
    Small,
}

/// A stretch of text set one way. A line break inside a paragraph is one of
/// the characters UAX #14 ends a line at, such as `U+000B`.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    pub font: FontSpec,
    pub size: f64,
    /// Added after each character (`spc`).
    pub spacing: f64,
    /// How far above the baseline the text stands, as a percentage of its
    /// size: positive for superscript, negative for subscript (`baseline`).
    pub baseline: f64,
    pub caps: Caps,
    /// The BCP 47 tag of the text's language.
    pub language: Option<String>,
    /// Whether the font's kerning is applied.
    pub kern: bool,
}

/// A distance between lines or paragraphs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spacing {
    /// A percentage of the single line height of the text's size.
    Percent(f64),
    Points(f64),
}

/// Where the lines of a paragraph stand across the frame (`algn`,
/// ECMA-376-1 20.1.10.59).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    /// The words are spread across the width, but not on a paragraph's last
    /// line or a line ended by a break.
    Justify,
    /// The words are spread across the width on every line.
    Distributed,
}

/// How a paragraph is set (`pPr`, ECMA-376-1 21.1.2.2.7).
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphStyle {
    pub align: Align,
    pub rtl: bool,
    pub before: Spacing,
    pub after: Spacing,
    pub line: Spacing,
    /// The distance from the frame's left edge to the text.
    pub margin_left: f64,
    /// Added to the margin on the side the first line starts from.
    pub indent: f64,
    pub margin_right: f64,
    /// Whether a word of Latin letters may be broken between any two of them
    /// (`latinLnBrk`).
    pub latin_break: bool,
    /// Whether an ideographic comma or full stop may stand past the margin
    /// (`hangingPunct`).
    pub hanging_punctuation: bool,
    /// The paragraph's own tab stops (`tabLst`).
    pub tabs: Vec<Tab>,
    /// The distance between tab stops past those (`defTabSz`).
    pub default_tab: f64,
    pub bullet: Option<Bullet>,
    /// The list level (`lvl`), from 0.
    pub level: u8,
}

/// The distance between tab stops of a presentation that gives none: 914400
/// EMU (ECMA-376-1 19.2.1.26, `defTabSz`).
const DEFAULT_TAB: f64 = 72.0;

impl Default for ParagraphStyle {
    fn default() -> ParagraphStyle {
        ParagraphStyle {
            align: Align::Left,
            rtl: false,
            before: Spacing::Points(0.0),
            after: Spacing::Points(0.0),
            line: Spacing::Percent(100.0),
            margin_left: 0.0,
            indent: 0.0,
            margin_right: 0.0,
            latin_break: false,
            hanging_punctuation: false,
            tabs: Vec::new(),
            default_tab: DEFAULT_TAB,
            bullet: None,
            level: 0,
        }
    }
}

/// The runs of a paragraph. A paragraph with no text has one run with no
/// text, which gives its line a size.
#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    pub runs: Vec<Run>,
    pub style: ParagraphStyle,
}

/// The area text is set in, inside its insets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub width: f64,
}

/// The height of a single line, as a multiple of the size of its largest
/// text, as PowerPoint's PDF export places lines.
const SINGLE_LINE: f64 = 1.2;
/// The percentage of single line spacing, at which the baseline stands where
/// the font's ascent and descent put it.
const SINGLE: f64 = 100.0;
/// Where the baseline stands in a line of any other spacing, from its top,
/// as a part of its height, as PowerPoint's PDF export places it.
const SPACED_BASELINE: f64 = 0.75;

impl Spacing {
    /// The distance in points, for text of `size`.
    fn points(self, size: f64) -> f64 {
        match self {
            Spacing::Percent(percent) => percent / SINGLE * SINGLE_LINE * size,
            Spacing::Points(points) => points,
        }
    }

    fn value(self) -> f64 {
        match self {
            Spacing::Percent(value) | Spacing::Points(value) => value,
        }
    }
}

/// The paragraphs set in the frame, from its top left corner down.
///
/// Small capitals are refused with
/// [`TypesetError::Unsupported`].
pub fn layout(
    paragraphs: &[Paragraph],
    frame: &Frame,
    fonts: &FontSet,
) -> Result<TextLayout, TypesetError> {
    measurable(paragraphs, frame)?;
    let mut set = TextLayout::default();
    let numbers = bullet::numbers(paragraphs);
    for (index, paragraph) in paragraphs.iter().enumerate() {
        let shown = Shown::new(&paragraph.runs)?;
        let base = if paragraph.style.rtl {
            Level::rtl()
        } else {
            Level::ltr()
        };
        let directions = BidiInfo::new(&shown.text, Some(base));
        let text = Text::new(&shown, &paragraph.runs, &directions, fonts)?;
        let style = &paragraph.style;
        let hanging = (style.indent < 0.0).then_some(if style.rtl {
            style.margin_right
        } else {
            style.margin_left
        });
        let stops = Stops::new(&style.tabs, style.default_tab, hanging);
        let lines = Setting {
            text: &text,
            style,
            frame,
            paragraph: index,
            stops: &stops,
            marker: Marker::new(paragraph, numbers[index], base, fonts)?,
        };
        lines.set_in(&mut set, index == 0, index + 1 == paragraphs.len())?;
    }
    Ok(set)
}

/// Whether every number of the paragraphs and the frame is one to set text
/// by.
fn measurable(paragraphs: &[Paragraph], frame: &Frame) -> Result<(), TypesetError> {
    let finite = |value: f64, what: &'static str| {
        if value.is_finite() {
            Ok(())
        } else {
            Err(TypesetError::BadMeasure(what))
        }
    };
    finite(frame.width, "the frame's width")?;
    for paragraph in paragraphs {
        if paragraph.runs.is_empty() {
            return Err(TypesetError::EmptyParagraph);
        }
        for run in &paragraph.runs {
            if !(run.size.is_finite() && run.size > 0.0) {
                return Err(TypesetError::BadMeasure("a run's size"));
            }
            finite(run.spacing, "a run's spacing")?;
            finite(run.baseline, "a run's baseline")?;
        }
        let style = &paragraph.style;
        for tab in &style.tabs {
            finite(tab.position, "a tab stop")?;
        }
        finite(style.default_tab, "the distance between tab stops")?;
        match style.bullet.as_ref().map(|b| b.size) {
            Some(BulletSize::Percent(value) | BulletSize::Points(value))
                if !(value.is_finite() && value > 0.0) =>
            {
                return Err(TypesetError::BadMeasure("a bullet's size"));
            }
            _ => {}
        }
        if let Some(BulletKind::Picture { aspect }) = style.bullet.as_ref().map(|b| &b.kind) {
            finite(*aspect, "a picture bullet's shape")?;
        }
        for margin in [style.margin_left, style.indent, style.margin_right] {
            finite(margin, "a margin")?;
        }
        for spacing in [style.before, style.after, style.line] {
            finite(spacing.value(), "a spacing")?;
        }
    }
    Ok(())
}

/// What a line is set in: the room from `left` that is `width` wide.
struct Room {
    left: f64,
    width: f64,
    /// How far the line starts from the edge its tab stops are measured from.
    lead: f64,
}

/// A paragraph's bullet or number, shaped.
struct Marker {
    glyphs: Vec<Shaped>,
    picture: Option<(f64, f64)>,
    width: f64,
}

impl Marker {
    fn new(
        paragraph: &Paragraph,
        number: Option<u32>,
        base: Level,
        fonts: &FontSet,
    ) -> Result<Option<Marker>, TypesetError> {
        let Some(bullet) = &paragraph.style.bullet else {
            return Ok(None);
        };
        let Some(first) = paragraph.runs.first() else {
            return Ok(None);
        };
        if bullet::is_empty(paragraph) {
            return Ok(None);
        }
        let size = match bullet.size {
            BulletSize::Text => first.size,
            BulletSize::Percent(percent) => first.size * percent / SINGLE,
            BulletSize::Points(points) => points,
        };
        let text = match &bullet.kind {
            BulletKind::Character(text) => text.clone(),
            BulletKind::Number { scheme, .. } => scheme.label(number.unwrap_or(1)),
            BulletKind::Picture { aspect } => {
                return Ok(Some(Marker {
                    glyphs: Vec::new(),
                    picture: Some((size * aspect, size)),
                    width: size * aspect,
                }))
            }
        };
        let run = [Run {
            text,
            font: bullet.font.clone().unwrap_or_else(|| first.font.clone()),
            size,
            spacing: 0.0,
            baseline: 0.0,
            caps: Caps::None,
            language: first.language.clone(),
            kern: first.kern,
        }];
        let shown = Shown::new(&run)?;
        let directions = BidiInfo::new(&shown.text, Some(base));
        let text = Text::new(&shown, &run, &directions, fonts)?;
        let glyphs = shape_line(&text, &(0..shown.text.len()))?;
        let width = glyphs.iter().map(|glyph| glyph.advance).sum();
        Ok(Some(Marker {
            glyphs,
            picture: None,
            width,
        }))
    }
}

/// One paragraph being set.
struct Setting<'a> {
    text: &'a Text<'a>,
    style: &'a ParagraphStyle,
    frame: &'a Frame,
    paragraph: usize,
    stops: &'a Stops,
    marker: Option<Marker>,
}

impl Setting<'_> {
    /// The paragraph's lines, added below what `set` holds.
    fn set_in(&self, set: &mut TextLayout, first: bool, last: bool) -> Result<(), TypesetError> {
        let style = self.style;
        let breaks = Breaks::new(
            self.text,
            style.latin_break,
            style.hanging_punctuation,
            self.stops,
        )?;
        let length = self.text.as_str().len();
        let mut start = 0;
        loop {
            let room = self.room(start == 0);
            let mut ends = breaks.ends(start, room.width, room.lead);
            // A line shaped on its own can be wider than the sum of its
            // parts in the paragraph; it then ends sooner.
            let (end, shaped) = loop {
                let end = ends.pop().unwrap_or(length);
                let shaped = self.shaped(&breaks, &(start..end), &room)?;
                if ends.is_empty()
                    || fits(
                        self.width(&breaks, &(start..end), &room, &shaped),
                        room.width,
                    )
                {
                    break (end, shaped);
                }
            };
            let line = start..end;
            let hard = self.text.as_str()[line.clone()].ends_with(HARD_BREAKS);
            let (size, ascent) = self.measure(&line);
            if start == 0 && !first {
                set.height += style.before.points(size);
            }
            let height = style.line.points(size);
            let baseline = set.height
                + match style.line {
                    Spacing::Percent(percent) if (percent - SINGLE).abs() < f64::EPSILON => ascent,
                    _ => SPACED_BASELINE * height,
                };
            let spread = match style.align {
                Align::Distributed => true,
                Align::Justify => end < length && !hard,
                _ => false,
            };
            self.place(
                set,
                &breaks,
                &line,
                shaped,
                &room,
                (baseline, height),
                spread,
            );
            set.height += height;
            start = end;
            // A break at the very end leaves an empty line after it.
            if start >= length && !(hard && !line.is_empty()) {
                if !last {
                    set.height += style.after.points(size);
                }
                return Ok(());
            }
        }
    }

    /// How far the first line's text starts from its bullet's leading edge,
    /// and how far that start is from the frame's edge.
    fn first_start(&self) -> Option<(f64, f64)> {
        let style = self.style;
        let marker = self.marker.as_ref()?;
        let margin = if style.rtl {
            style.margin_right
        } else {
            style.margin_left
        };
        let bullet = margin + style.indent;
        let end = bullet + marker.width;
        let text = if style.indent < 0.0 {
            end.max(margin)
        } else {
            end
        };
        Some((text - bullet, text))
    }

    fn room(&self, first_line: bool) -> Room {
        let style = self.style;
        let indent = if first_line { style.indent } else { 0.0 };
        let (margin, far) = if style.rtl {
            (style.margin_right, style.margin_left)
        } else {
            (style.margin_left, style.margin_right)
        };
        let lead = match self.first_start() {
            Some((_, text)) if first_line => text,
            _ => margin + indent,
        };
        Room {
            left: if style.rtl { far } else { lead },
            width: self.frame.width - lead - far,
            lead,
        }
    }

    /// The glyphs of the line `line`, from the left, with its tabs at their
    /// stops.
    fn shaped(
        &self,
        breaks: &Breaks<'_>,
        line: &Range<usize>,
        room: &Room,
    ) -> Result<Vec<Shaped>, TypesetError> {
        let mut glyphs = shape_line(self.text, line)?;
        let (content, _) = breaks.content(line, room.width, room.lead);
        let (_, advances) = self.stops.lay(
            self.text.as_str(),
            &(line.start..content),
            room.lead,
            |part| {
                glyphs
                    .iter()
                    .filter(|glyph| part.contains(&glyph.cluster))
                    .map(|glyph| glyph.advance)
                    .sum()
            },
        );
        for (at, advance) in advances {
            for glyph in glyphs.iter_mut().filter(|glyph| glyph.cluster == at) {
                glyph.advance = advance;
            }
        }
        Ok(glyphs)
    }

    /// The width the shaped line takes up.
    fn width(
        &self,
        breaks: &Breaks<'_>,
        line: &Range<usize>,
        room: &Room,
        shaped: &[Shaped],
    ) -> f64 {
        let (content, _) = breaks.content(line, room.width, room.lead);
        shaped
            .iter()
            .filter(|glyph| glyph.cluster < content)
            .map(|glyph| glyph.advance)
            .sum()
    }

    /// The largest size on the line, and how far the baseline of a single
    /// spaced line stands below its top.
    fn measure(&self, line: &Range<usize>) -> (f64, f64) {
        let spans = &self.text.shown.spans;
        let length = self.text.as_str().len();
        let mut held: Vec<usize> = (0..spans.len())
            .filter(|&i| spans[i].start < line.end && spans[i].end > line.start)
            .collect();
        if held.is_empty() {
            // An empty line takes the size of the run at its place: the last
            // for one after the text, the first for a paragraph with none.
            held.push(if length == 0 {
                0
            } else {
                spans.len().saturating_sub(1)
            });
        }
        held.iter().fold((0.0, 0.0), |(size, ascent), &i| {
            let run = &self.text.runs[i];
            let face = &self.text.primary[i];
            let share = face.ascent() / (face.ascent() + face.descent());
            (
                f64::max(size, run.size),
                f64::max(ascent, SINGLE_LINE * run.size * share),
            )
        })
    }

    /// Adds the line to `set`, aligned in its room.
    #[allow(clippy::too_many_arguments)]
    fn place(
        &self,
        set: &mut TextLayout,
        breaks: &Breaks<'_>,
        line: &Range<usize>,
        mut shaped: Vec<Shaped>,
        room: &Room,
        (baseline, height): (f64, f64),
        spread: bool,
    ) {
        let (content, _) = breaks.content(line, room.width, room.lead);
        let mut width = self.width(breaks, line, room, &shaped);
        if spread {
            width += self.spread(&mut shaped, content, room.width - width);
        }
        let extra = room.width - width;
        let offset = match self.style.align {
            Align::Left => 0.0,
            Align::Center => extra / 2.0,
            Align::Right => extra,
            // A line that is not spread starts where its direction does.
            Align::Justify | Align::Distributed if self.style.rtl => extra,
            Align::Justify | Align::Distributed => 0.0,
        };
        let x = room.left + offset;
        // In a right-to-left paragraph what hangs stands left of the text.
        let hanging: f64 = if self.style.rtl {
            shaped
                .iter()
                .take_while(|glyph| glyph.cluster >= content)
                .map(|glyph| glyph.advance)
                .sum()
        } else {
            0.0
        };
        let mut pen = x - hanging;
        let first = set.glyphs.len();
        if line.start == 0 {
            self.place_marker(set, (x, width), baseline);
        }
        for glyph in shaped {
            if self.text.as_str()[glyph.cluster..].starts_with('\t') {
                pen += glyph.advance;
                continue;
            }
            set.glyphs.push(Glyph {
                face: glyph.face,
                id: glyph.glyph,
                x: pen + glyph.x_offset,
                y: baseline - glyph.rise,
                size: glyph.size,
                cluster: self.text.shown.origin(glyph.cluster),
                run: glyph.run,
                bullet: false,
            });
            pen += glyph.advance;
        }
        set.lines.push(Line {
            paragraph: self.paragraph,
            rect: Rect {
                x,
                y: set.height,
                width,
                height,
            },
            baseline,
            range: self.text.shown.origin(line.start)..self.text.shown.origin(line.end),
            glyphs: first..set.glyphs.len(),
        });
    }

    /// Adds the bullet of a first line whose text starts at `x` and is
    /// `width` wide.
    fn place_marker(&self, set: &mut TextLayout, (x, width): (f64, f64), baseline: f64) {
        let (Some(marker), Some((gap, _))) = (&self.marker, self.first_start()) else {
            return;
        };
        let left = if self.style.rtl {
            x + width + gap - marker.width
        } else {
            x - gap
        };
        if let Some((w, height)) = marker.picture {
            set.pictures.push(PictureBullet {
                paragraph: self.paragraph,
                rect: Rect {
                    x: left,
                    y: baseline - height,
                    width: w,
                    height,
                },
            });
        }
        let mut pen = left;
        for glyph in &marker.glyphs {
            set.glyphs.push(Glyph {
                face: glyph.face,
                id: glyph.glyph,
                x: pen + glyph.x_offset,
                y: baseline - glyph.rise,
                size: glyph.size,
                cluster: 0,
                run: 0,
                bullet: true,
            });
            pen += glyph.advance;
        }
    }

    /// Widens the spaces between words, and the places between Chinese and
    /// Japanese characters, before `content` by `extra` in all, and returns
    /// what was added.
    fn spread(&self, shaped: &mut [Shaped], content: usize, extra: f64) -> f64 {
        if extra <= 0.0 {
            return 0.0;
        }
        let text = self.text.as_str();
        let last = shaped
            .iter()
            .map(|glyph| glyph.cluster)
            .filter(|&at| at < content)
            .max();
        // What a tab has put at its stop stays there.
        let tab = text[..content].rfind('\t');
        let opens = |glyph: &Shaped| {
            glyph.cluster < content
                && tab.is_none_or(|tab| glyph.cluster > tab)
                && Some(glyph.cluster) != last
                && text[glyph.cluster..]
                    .chars()
                    .next()
                    .is_some_and(|c| c == ' ' || has_cjk(c.encode_utf8(&mut [0; 4])))
        };
        let gaps = shaped.iter().filter(|glyph| opens(glyph)).count();
        if gaps == 0 {
            return 0.0;
        }
        let each = extra / gaps as f64;
        for glyph in shaped.iter_mut() {
            if opens(glyph) {
                glyph.advance += each;
            }
        }
        extra
    }
}

/// The glyphs of the bytes `line` of `text`, from the left.
fn shape_line(text: &Text<'_>, line: &Range<usize>) -> Result<Vec<Shaped>, TypesetError> {
    let soft = text.as_str()[line.clone()]
        .ends_with(SOFT_HYPHEN)
        .then(|| line.end - SOFT_HYPHEN.len_utf8());
    let mut glyphs = Vec::new();
    for (run, level) in visual_runs(text.directions, line) {
        let mut items: Vec<_> = text
            .items
            .iter()
            .filter(|item| item.range.start < run.end && item.range.end > run.start)
            .collect();
        if level.is_rtl() {
            items.reverse();
        }
        for item in items {
            let range = item.range.start.max(run.start)..item.range.end.min(run.end);
            let mut piece = text.shape(item, &range, level.is_rtl())?;
            if let Some(at) = soft.filter(|at| range.contains(at)) {
                let hyphen = text.hyphen(item, at)?;
                if level.is_rtl() {
                    piece.splice(0..0, hyphen);
                } else {
                    piece.extend(hyphen);
                }
            }
            glyphs.append(&mut piece);
        }
    }
    Ok(glyphs)
}
