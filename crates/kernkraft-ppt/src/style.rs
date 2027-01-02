// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Character and paragraph formatting (MS-PPT sections 2.9.14 to 2.9.39),
//! each field present only where its mask says so.

use crate::record::{Fields, Record};
use crate::PptError;

/// A colour of a text or a bullet (section 2.12.2): a place in the colour
/// scheme or an sRGB value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextColour {
    Scheme(u8),
    Rgb([u8; 3]),
}

impl TextColour {
    fn read(fields: &mut Fields) -> Result<Option<TextColour>, PptError> {
        let [r, g, b, index] = fields.u32()?.to_le_bytes();
        Ok(match index {
            0..=7 => Some(TextColour::Scheme(index)),
            0xFE => Some(TextColour::Rgb([r, g, b])),
            _ => None,
        })
    }
}

/// Character formatting. `None` leaves the field to what the text inherits.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CharStyle {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub shadow: Option<bool>,
    pub emboss: Option<bool>,
    pub font: Option<u16>,
    pub east_asian_font: Option<u16>,
    pub symbol_font: Option<u16>,
    /// In points.
    pub size: Option<i16>,
    pub colour: Option<TextColour>,
    /// The baseline as a percentage of the line height, positive for above.
    pub position: Option<i16>,
    /// The run's grouping for what a later version keeps beside it
    /// (`pp9rt`, section 2.9.16). Nothing inherits it.
    pub group: u8,
}

/// The bits of `CFMasks` (section 2.9.15).
mod cf {
    pub const BOLD: u32 = 1 << 0;
    pub const ITALIC: u32 = 1 << 1;
    pub const UNDERLINE: u32 = 1 << 2;
    pub const SHADOW: u32 = 1 << 4;
    pub const EMBOSS: u32 = 1 << 9;
    /// Any of these, or a run grouping, means `fontStyle` is there.
    pub const STYLE: u32 = 0x3C00 | 0x2B7;
    /// Where `pp9rt` lies in `fontStyle`, four bits.
    pub const GROUP_SHIFT: u16 = 10;
    pub const GROUP: u16 = 0xF;
    pub const TYPEFACE: u32 = 1 << 16;
    pub const SIZE: u32 = 1 << 17;
    pub const COLOR: u32 = 1 << 18;
    pub const POSITION: u32 = 1 << 19;
    pub const EA_TYPEFACE: u32 = 1 << 21;
    pub const ANSI_TYPEFACE: u32 = 1 << 22;
    pub const SYMBOL_TYPEFACE: u32 = 1 << 23;
}

impl CharStyle {
    pub fn read(fields: &mut Fields) -> Result<CharStyle, PptError> {
        let mask = fields.u32()?;
        let mut out = CharStyle::default();
        if mask & cf::STYLE != 0 {
            let style = fields.u16()?;
            let bit = |m: u32, b: u16| (mask & m != 0).then_some(style & b != 0);
            out.bold = bit(cf::BOLD, 1 << 0);
            out.italic = bit(cf::ITALIC, 1 << 1);
            out.underline = bit(cf::UNDERLINE, 1 << 2);
            out.shadow = bit(cf::SHADOW, 1 << 4);
            out.emboss = bit(cf::EMBOSS, 1 << 9);
            out.group = ((style >> cf::GROUP_SHIFT) & cf::GROUP) as u8;
        }
        if mask & cf::TYPEFACE != 0 {
            out.font = Some(fields.u16()?);
        }
        if mask & cf::EA_TYPEFACE != 0 {
            out.east_asian_font = Some(fields.u16()?);
        }
        if mask & cf::ANSI_TYPEFACE != 0 {
            fields.u16()?;
        }
        if mask & cf::SYMBOL_TYPEFACE != 0 {
            out.symbol_font = Some(fields.u16()?);
        }
        if mask & cf::SIZE != 0 {
            out.size = Some(fields.i16()?);
        }
        if mask & cf::COLOR != 0 {
            out.colour = TextColour::read(fields)?;
        }
        if mask & cf::POSITION != 0 {
            out.position = Some(fields.i16()?);
        }
        Ok(out)
    }

    /// `self` with every field it leaves unsaid taken from `under`.
    pub fn over(&self, under: &CharStyle) -> CharStyle {
        CharStyle {
            bold: self.bold.or(under.bold),
            italic: self.italic.or(under.italic),
            underline: self.underline.or(under.underline),
            shadow: self.shadow.or(under.shadow),
            emboss: self.emboss.or(under.emboss),
            font: self.font.or(under.font),
            east_asian_font: self.east_asian_font.or(under.east_asian_font),
            symbol_font: self.symbol_font.or(under.symbol_font),
            size: self.size.or(under.size),
            colour: self.colour.or(under.colour),
            position: self.position.or(under.position),
            group: self.group,
        }
    }
}

/// A tab stop (section 2.9.24): its place in master units and its kind.
pub(crate) type TabStop = (i16, u16);

/// Paragraph formatting.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ParagraphStyle {
    pub bullet: Option<bool>,
    pub bullet_has_font: Option<bool>,
    pub bullet_has_colour: Option<bool>,
    pub bullet_has_size: Option<bool>,
    /// Whether the bullet counts, and its scheme
    /// (`TextAutoNumberSchemeEnum`, section 2.13.28) and first number.
    pub numbered: Option<bool>,
    pub scheme: Option<(u16, u16)>,
    /// A UTF-16 unit.
    pub bullet_char: Option<u16>,
    pub bullet_font: Option<u16>,
    /// A percentage of the text's size from 25 to 400, or points negated.
    pub bullet_size: Option<i16>,
    pub bullet_colour: Option<TextColour>,
    /// `TextAlignmentEnum` (section 2.13.27).
    pub align: Option<u16>,
    /// A percentage of a line where positive, master units negated else.
    pub line_spacing: Option<i16>,
    pub space_before: Option<i16>,
    pub space_after: Option<i16>,
    /// In master units.
    pub left_margin: Option<i16>,
    pub indent: Option<i16>,
    pub tab_size: Option<u16>,
    pub tabs: Option<Vec<TabStop>>,
    /// `TextFontAlignmentEnum` (section 2.13.31).
    pub font_align: Option<u16>,
    pub east_asian_break: Option<bool>,
    pub latin_break: Option<bool>,
    pub hanging_punctuation: Option<bool>,
    /// Right to left.
    pub rtl: Option<bool>,
}

/// The bits of `PFMasks` (section 2.9.21).
mod pf {
    pub const HAS_BULLET: u32 = 1 << 0;
    pub const BULLET_HAS_FONT: u32 = 1 << 1;
    pub const BULLET_HAS_COLOR: u32 = 1 << 2;
    pub const BULLET_HAS_SIZE: u32 = 1 << 3;
    pub const BULLET_FONT: u32 = 1 << 4;
    pub const BULLET_COLOR: u32 = 1 << 5;
    pub const BULLET_SIZE: u32 = 1 << 6;
    pub const BULLET_CHAR: u32 = 1 << 7;
    pub const LEFT_MARGIN: u32 = 1 << 8;
    pub const INDENT: u32 = 1 << 10;
    pub const ALIGN: u32 = 1 << 11;
    pub const LINE_SPACING: u32 = 1 << 12;
    pub const SPACE_BEFORE: u32 = 1 << 13;
    pub const SPACE_AFTER: u32 = 1 << 14;
    pub const DEFAULT_TAB: u32 = 1 << 15;
    pub const FONT_ALIGN: u32 = 1 << 16;
    pub const CHAR_WRAP: u32 = 1 << 17;
    pub const WORD_WRAP: u32 = 1 << 18;
    pub const OVERFLOW: u32 = 1 << 19;
    pub const TAB_STOPS: u32 = 1 << 20;
    pub const TEXT_DIRECTION: u32 = 1 << 21;
}

pub(crate) fn tab_stops(fields: &mut Fields) -> Result<Vec<TabStop>, PptError> {
    let count = fields.u16()?;
    (0..count)
        .map(|_| Ok((fields.i16()?, fields.u16()?)))
        .collect()
}

impl ParagraphStyle {
    pub fn read(fields: &mut Fields) -> Result<ParagraphStyle, PptError> {
        let mask = fields.u32()?;
        let mut out = ParagraphStyle::default();
        let flags =
            pf::HAS_BULLET | pf::BULLET_HAS_FONT | pf::BULLET_HAS_COLOR | pf::BULLET_HAS_SIZE;
        if mask & flags != 0 {
            let value = fields.u16()?;
            let bit = |m: u32, b: u16| (mask & m != 0).then_some(value & b != 0);
            out.bullet = bit(pf::HAS_BULLET, 1);
            out.bullet_has_font = bit(pf::BULLET_HAS_FONT, 2);
            out.bullet_has_colour = bit(pf::BULLET_HAS_COLOR, 4);
            out.bullet_has_size = bit(pf::BULLET_HAS_SIZE, 8);
        }
        if mask & pf::BULLET_CHAR != 0 {
            out.bullet_char = Some(fields.u16()?);
        }
        if mask & pf::BULLET_FONT != 0 {
            out.bullet_font = Some(fields.u16()?);
        }
        if mask & pf::BULLET_SIZE != 0 {
            out.bullet_size = Some(fields.i16()?);
        }
        if mask & pf::BULLET_COLOR != 0 {
            out.bullet_colour = TextColour::read(fields)?;
        }
        if mask & pf::ALIGN != 0 {
            out.align = Some(fields.u16()?);
        }
        if mask & pf::LINE_SPACING != 0 {
            out.line_spacing = Some(fields.i16()?);
        }
        if mask & pf::SPACE_BEFORE != 0 {
            out.space_before = Some(fields.i16()?);
        }
        if mask & pf::SPACE_AFTER != 0 {
            out.space_after = Some(fields.i16()?);
        }
        if mask & pf::LEFT_MARGIN != 0 {
            out.left_margin = Some(fields.i16()?);
        }
        if mask & pf::INDENT != 0 {
            out.indent = Some(fields.i16()?);
        }
        if mask & pf::DEFAULT_TAB != 0 {
            out.tab_size = Some(fields.u16()?);
        }
        if mask & pf::TAB_STOPS != 0 {
            out.tabs = Some(tab_stops(fields)?);
        }
        if mask & pf::FONT_ALIGN != 0 {
            out.font_align = Some(fields.u16()?);
        }
        if mask & (pf::CHAR_WRAP | pf::WORD_WRAP | pf::OVERFLOW) != 0 {
            let value = fields.u16()?;
            let bit = |m: u32, b: u16| (mask & m != 0).then_some(value & b != 0);
            out.east_asian_break = bit(pf::CHAR_WRAP, 1);
            // The binary flag keeps words whole; DrawingML's says they may break.
            out.latin_break = bit(pf::WORD_WRAP, 2).map(|keeps| !keeps);
            out.hanging_punctuation = bit(pf::OVERFLOW, 4);
        }
        if mask & pf::TEXT_DIRECTION != 0 {
            out.rtl = Some(fields.u16()? == 1);
        }
        Ok(out)
    }

    /// `self` with every field it leaves unsaid taken from `under`.
    pub fn over(&self, under: &ParagraphStyle) -> ParagraphStyle {
        ParagraphStyle {
            bullet: self.bullet.or(under.bullet),
            bullet_has_font: self.bullet_has_font.or(under.bullet_has_font),
            bullet_has_colour: self.bullet_has_colour.or(under.bullet_has_colour),
            bullet_has_size: self.bullet_has_size.or(under.bullet_has_size),
            numbered: self.numbered.or(under.numbered),
            scheme: self.scheme.or(under.scheme),
            bullet_char: self.bullet_char.or(under.bullet_char),
            bullet_font: self.bullet_font.or(under.bullet_font),
            bullet_size: self.bullet_size.or(under.bullet_size),
            bullet_colour: self.bullet_colour.or(under.bullet_colour),
            align: self.align.or(under.align),
            line_spacing: self.line_spacing.or(under.line_spacing),
            space_before: self.space_before.or(under.space_before),
            space_after: self.space_after.or(under.space_after),
            left_margin: self.left_margin.or(under.left_margin),
            indent: self.indent.or(under.indent),
            tab_size: self.tab_size.or(under.tab_size),
            tabs: self.tabs.clone().or_else(|| under.tabs.clone()),
            font_align: self.font_align.or(under.font_align),
            east_asian_break: self.east_asian_break.or(under.east_asian_break),
            latin_break: self.latin_break.or(under.latin_break),
            hanging_punctuation: self.hanging_punctuation.or(under.hanging_punctuation),
            rtl: self.rtl.or(under.rtl),
        }
    }
}

/// The formatting of one indent level.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LevelStyle {
    pub paragraph: ParagraphStyle,
    pub character: CharStyle,
}

impl LevelStyle {
    pub fn over(&self, under: &LevelStyle) -> LevelStyle {
        LevelStyle {
            paragraph: self.paragraph.over(&under.paragraph),
            character: self.character.over(&under.character),
        }
    }
}

/// Indent levels a text can have (section 2.2.13).
pub(crate) const LEVELS: usize = 5;

/// The styles of the five levels of one kind of text.
pub(crate) type TextStyle = [LevelStyle; LEVELS];

/// Text types from this `recInstance` on name each level they give (section
/// 2.9.36).
const FIRST_NUMBERED: u16 = 5;

/// The levels of a TextMasterStyleAtom (section 2.9.35).
pub(crate) fn master_style(record: &Record) -> Result<TextStyle, PptError> {
    let mut fields = Fields::new(record.data);
    let count = usize::from(fields.u16()?);
    if count > LEVELS {
        return Err(PptError::Malformed("a text style has too many levels"));
    }
    let mut out = TextStyle::default();
    for n in 0..count {
        let level = if record.instance >= FIRST_NUMBERED {
            usize::from(fields.u16()?)
        } else {
            n
        };
        let paragraph = ParagraphStyle::read(&mut fields)?;
        let character = CharStyle::read(&mut fields)?;
        let slot = out
            .get_mut(level)
            .ok_or(PptError::Malformed("a text style names a level past five"))?;
        *slot = LevelStyle {
            paragraph,
            character,
        };
    }
    Ok(out)
}

/// The document's defaults: the paragraph (with its reserved word) and
/// character exceptions (sections 2.9.13 and 2.9.19).
pub(crate) fn default_paragraph(record: &Record) -> Result<ParagraphStyle, PptError> {
    let mut fields = Fields::new(record.data);
    fields.u16()?;
    ParagraphStyle::read(&mut fields)
}

pub(crate) fn default_character(record: &Record) -> Result<CharStyle, PptError> {
    CharStyle::read(&mut Fields::new(record.data))
}

/// A ruler's margins (section 2.9.30), which stand over the style's.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Ruler {
    pub tab_size: Option<u16>,
    pub tabs: Option<Vec<TabStop>>,
    pub left_margin: [Option<i16>; LEVELS],
    pub indent: [Option<i16>; LEVELS],
}

impl Ruler {
    pub fn read(record: &Record) -> Result<Ruler, PptError> {
        let mut fields = Fields::new(record.data);
        let mask = fields.u32()?;
        let mut out = Ruler::default();
        let has = |bit: u32| mask & (1 << bit) != 0;
        if has(1) {
            fields.u16()?;
        }
        if has(0) {
            out.tab_size = Some(fields.u16()?);
        }
        if has(2) {
            out.tabs = Some(tab_stops(&mut fields)?);
        }
        // The margins (bits 3 to 7) and indents (bits 8 to 12) of each level
        // lie level by level.
        for (level, (margin, indent)) in
            (0u32..).zip(out.left_margin.iter_mut().zip(out.indent.iter_mut()))
        {
            if has(3 + level) {
                *margin = Some(fields.i16()?);
            }
            if has(8 + level) {
                *indent = Some(fields.i16()?);
            }
        }
        Ok(out)
    }
}
