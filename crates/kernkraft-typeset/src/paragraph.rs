// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The paragraphs of a text frame and how they are set, in the terms of
//! DrawingML text (ECMA-376 Part 1, 21.1.2). Lengths are in points.

use std::borrow::Cow;

use unicode_bidi::{BidiInfo, Level};

use crate::bullet::{self, Bullet, BulletKind, BulletSize};
use crate::fonts::FontSet;
use crate::frame::{arrange, Autofit, Frame, Overflow, Upright};
use crate::items::{Shown, Text};
use crate::line::{Line, Rect, TextLayout};
use crate::setting::{placed, shape_label, Marker, Setting};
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
    /// A box the run stands for, such as an equation. Its text is then one
    /// [`OBJECT`] and its family only says how tall a plain line beside it
    /// is.
    pub inline: Option<Inline>,
}

/// The size superscript and subscript glyphs are drawn at, as a part of the
/// run's size, as PowerPoint's PDF export shows it.
pub const RAISED_SIZE: f64 = 2.0 / 3.0;

/// The character a run that stands for a box holds (Unicode's object
/// replacement character, whose line breaking class is `CB`).
pub const OBJECT: char = '\u{fffc}';

/// A box set in a line as if it were a character.
#[derive(Debug, Clone, PartialEq)]
pub struct Inline {
    /// The size of the run its parts were measured at. A run set at another
    /// size, as shrunk text is, scales them.
    pub size: f64,
    /// Its parts, in order. A line may be broken between any two.
    pub parts: Vec<InlinePart>,
}

/// One unbroken stretch of an [`Inline`] box.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct InlinePart {
    pub width: f64,
    /// How far it reaches above the baseline.
    pub ascent: f64,
    /// How far it reaches below the baseline.
    pub descent: f64,
    /// It starts a line of its own.
    pub new_line: bool,
    /// What follows it starts a line of its own.
    pub ends_line: bool,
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

/// The height of a single line, as a multiple of the size of its largest
/// text, as PowerPoint's PDF export places lines.
pub(crate) const SINGLE_LINE: f64 = 1.2;
/// The width lines are set in when they are not to wrap: wider than any
/// page.
const UNWRAPPED: f64 = 1.0e7;
/// What ends text that is cut off with an ellipsis.
const ELLIPSIS: &str = "\u{2026}";
/// The percentage of single line spacing, at which the baseline stands where
/// the font's ascent and descent put it.
pub(crate) const SINGLE: f64 = 100.0;
/// How far past its room a line may reach and still be drawn.
const ROUNDED: f64 = 1e-6;

impl Spacing {
    /// The distance in points, for text of `size`.
    pub(crate) fn points(self, size: f64) -> f64 {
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

/// The paragraphs set in the frame and arranged in it.
pub fn layout(
    paragraphs: &[Paragraph],
    frame: &Frame,
    fonts: &FontSet,
) -> Result<TextLayout, TypesetError> {
    measurable(paragraphs, frame)?;
    let paragraphs = shrunk(paragraphs, frame.autofit);
    let upright = frame.direction.upright();
    let mut width = if frame.wrap {
        frame.column_width()
    } else {
        UNWRAPPED
    };
    if !frame.wrap {
        // The longest line says how wide the text is; it is then set again
        // in that width so that its lines align with one another.
        let set = set_all(&paragraphs, width, upright, fonts)?;
        width = set
            .lines
            .iter()
            .filter_map(|line| {
                let style = &paragraphs.get(line.paragraph)?.style;
                let margins = style.margin_left + style.margin_right + style.indent.max(0.0);
                Some(line.rect.width + margins)
            })
            .fold(0.0, f64::max);
    }
    let mut set = set_all(&paragraphs, width, upright, fonts)?;
    set.width = width;
    let aligns: Vec<Align> = paragraphs.iter().map(|p| p.style.align).collect();
    arrange(&mut set, frame, &aligns);
    overflow(&mut set, &paragraphs, frame, fonts)?;
    set.size = size(&set, frame);
    Ok(set)
}

/// The paragraphs as a frame that shrinks its text draws them: PowerPoint
/// draws shrunk text at whole points.
fn shrunk(paragraphs: &[Paragraph], autofit: Autofit) -> Cow<'_, [Paragraph]> {
    let Autofit::Shrink {
        font_scale,
        line_reduction,
    } = autofit
    else {
        return Cow::Borrowed(paragraphs);
    };
    if font_scale == SINGLE && line_reduction == 0.0 {
        return Cow::Borrowed(paragraphs);
    }
    let scaled = |size: f64| {
        if font_scale == SINGLE {
            size
        } else {
            (size * font_scale / SINGLE).round().max(1.0)
        }
    };
    let mut paragraphs = paragraphs.to_vec();
    for paragraph in &mut paragraphs {
        for run in &mut paragraph.runs {
            run.size = scaled(run.size);
        }
        if let Spacing::Percent(percent) = &mut paragraph.style.line {
            *percent = (*percent - line_reduction).max(0.0);
        }
        if let Some(Bullet {
            size: BulletSize::Points(points),
            ..
        }) = &mut paragraph.style.bullet
        {
            *points = scaled(*points);
        }
    }
    Cow::Owned(paragraphs)
}

/// The paragraphs set one below another in lines `width` wide.
fn set_all(
    paragraphs: &[Paragraph],
    width: f64,
    upright: Upright,
    fonts: &FontSet,
) -> Result<TextLayout, TypesetError> {
    let mut set = TextLayout::default();
    let numbers = bullet::numbers(paragraphs);
    for (index, paragraph) in paragraphs.iter().enumerate() {
        let shown = Shown::new(&paragraph.runs);
        set.texts
            .push(paragraph.runs.iter().map(|run| run.text.as_str()).collect());
        let base = if paragraph.style.rtl {
            Level::rtl()
        } else {
            Level::ltr()
        };
        let directions = BidiInfo::new(&shown.text, Some(base));
        let text = Text::new(&shown, &paragraph.runs, &directions, fonts, upright)?;
        let style = &paragraph.style;
        let hanging = (style.indent < 0.0).then_some(if style.rtl {
            style.margin_right
        } else {
            style.margin_left
        });
        let stops = Stops::new(&style.tabs, style.default_tab, hanging);
        let original = std::mem::take(&mut set.texts);
        let lines = Setting {
            text: &text,
            original: &original[index],
            style,
            width,
            paragraph: index,
            stops: &stops,
            marker: Marker::new(paragraph, numbers[index], base, fonts, upright)?,
        };
        lines.set_in(&mut set, index == 0, index + 1 == paragraphs.len())?;
        set.texts = original;
    }
    Ok(set)
}

/// Says which lines are drawn, and ends the last with an ellipsis if the
/// frame asks for one.
fn overflow(
    set: &mut TextLayout,
    paragraphs: &[Paragraph],
    frame: &Frame,
    fonts: &FontSet,
) -> Result<(), TypesetError> {
    set.shown = set.lines.len();
    if frame.overflow == Overflow::Show {
        return Ok(());
    }
    let insets = frame.insets;
    set.clip = Some(Rect {
        x: insets.left,
        y: insets.top,
        width: frame.width - insets.left - insets.right,
        height: frame.height - insets.top - insets.bottom,
    });
    let (_, across) = frame.room();
    let inside = |line: &Line| {
        let y = if frame.direction.turned() {
            // Lines stacked to the right count from the far side.
            line.rect.y.min(across - line.rect.y - line.rect.height)
        } else {
            line.rect.y
        };
        y > -line.rect.height && line.rect.y + line.rect.height <= across + ROUNDED
    };
    set.shown = set.lines.iter().take_while(|line| inside(line)).count();
    let cut = set.shown < set.lines.len();
    let last = set.shown.checked_sub(1).and_then(|i| set.lines.get(i));
    let (Overflow::Ellipsis, true, Some(line)) = (frame.overflow, cut, last) else {
        return Ok(());
    };
    let Some(run) = paragraphs.get(line.paragraph).and_then(|p| p.runs.last()) else {
        return Ok(());
    };
    let glyphs = shape_label(
        ELLIPSIS.to_owned(),
        run,
        run.font.clone(),
        run.size,
        Level::ltr(),
        fonts,
        frame.direction.upright(),
    )?;
    let (mut pen, baseline) = (line.rect.x + line.rect.width, line.baseline);
    let start = set.glyphs.len();
    for glyph in glyphs {
        set.glyphs.push(placed(&glyph, pen, baseline, 0, 0, true));
        pen += glyph.advance;
    }
    set.ellipsis = start..set.glyphs.len();
    Ok(())
}

/// The box's size: its own, or for a box that grows, what its text needs.
fn size(set: &TextLayout, frame: &Frame) -> (f64, f64) {
    if frame.autofit != Autofit::Grow {
        return (frame.width, frame.height);
    }
    let insets = frame.insets;
    let (sides, ends) = (insets.left + insets.right, insets.top + insets.bottom);
    let mut size = (frame.width, frame.height);
    if frame.direction.turned() {
        size.0 = set.height + sides;
        if !frame.wrap {
            size.1 = set.width + ends;
        }
    } else {
        size.1 = set.height + ends;
        if !frame.wrap {
            size.0 = set.width + sides;
        }
    }
    size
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
    finite(frame.height, "the frame's height")?;
    let insets = frame.insets;
    for inset in [insets.left, insets.top, insets.right, insets.bottom] {
        finite(inset, "an inset")?;
    }
    finite(frame.columns.spacing, "the space between columns")?;
    finite(frame.rotation, "the text's turn")?;
    if let Autofit::Shrink {
        font_scale,
        line_reduction,
    } = frame.autofit
    {
        if !(font_scale.is_finite() && font_scale > 0.0) {
            return Err(TypesetError::BadMeasure("a font scale"));
        }
        finite(line_reduction, "a line spacing reduction")?;
    }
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
