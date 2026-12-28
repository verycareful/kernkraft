// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A body of text: its characters, the formatting runs over them and the
//! fields among them (MS-PPT sections 2.9.41 to 2.9.58).

use crate::links::Interaction;
use crate::metro::Kept;
use crate::record::{kind, Fields, Record};
use crate::style::{CharStyle, ParagraphStyle, Ruler};
use crate::PptError;

/// `TextTypeEnum` (section 2.13.33).
pub(crate) mod text_type {
    pub const TITLE: u32 = 0;
    pub const BODY: u32 = 1;
    pub const NOTES: u32 = 2;
    pub const OTHER: u32 = 4;
    pub const CENTER_BODY: u32 = 5;
    pub const CENTER_TITLE: u32 = 6;
    pub const HALF_BODY: u32 = 7;
    pub const QUARTER_BODY: u32 = 8;
    /// The number of types a master styles.
    pub const COUNT: usize = 9;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    SlideNumber,
    /// The date and time in a `DateTimeMCAtom` format.
    DateTime(u8),
    /// The date as the header and footer settings give it.
    GenericDate,
    Header,
    Footer,
}

/// A link or action over some of the characters.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextLink {
    pub begin: u32,
    pub end: u32,
    /// On pointing rather than on a click.
    pub hover: bool,
    pub interaction: Interaction,
}

/// How many run groupings there are.
const GROUPS: usize = 16;

/// The fields of a `TextSIException` (section 2.9.32) after its mask, of
/// which the language is returned; spelling and grammar marks are not carried.
pub(crate) fn special_exception(fields: &mut Fields, mask: u32) -> Result<Option<u16>, PptError> {
    if mask & (1 << 0) != 0 {
        fields.u16()?;
    }
    let mut language = None;
    if mask & (1 << 1) != 0 {
        language = Some(fields.u16()?);
    }
    if mask & (1 << 2) != 0 {
        fields.u16()?;
    }
    if mask & (1 << 6) != 0 {
        fields.u16()?;
    }
    if mask & (1 << 5) != 0 {
        fields.u32()?;
    }
    // Smart tags: a count, then that many indexes.
    if mask & (1 << 9) != 0 {
        for _ in 0..fields.u32()? {
            fields.u32()?;
        }
    }
    Ok(language)
}

/// A run of characters that share a paragraph's formatting.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParagraphRun {
    pub count: u32,
    pub level: u16,
    pub style: ParagraphStyle,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TextBody {
    pub kind: u32,
    /// The characters as UTF-16 units, without the closing paragraph break.
    pub chars: Vec<u16>,
    pub paragraphs: Vec<ParagraphRun>,
    pub characters: Vec<(u32, CharStyle)>,
    /// Each field and the character it replaces.
    pub fields: Vec<(u32, Field)>,
    /// Runs of characters and the language of each.
    pub languages: Vec<(u32, Option<u16>)>,
    pub ruler: Option<Ruler>,
    /// Runs of characters and the numbering of each.
    pub numbering: Vec<(u32, ParagraphStyle)>,
    /// Set where the shape's text is kept in the slide list: its index there.
    pub outline: Option<usize>,
    pub links: Vec<TextLink>,
    /// What the shape's newer copy adds, where its words are these.
    pub copy: Option<Kept>,
}

impl TextBody {
    /// The text the records make, a shape's textbox or one of the slide
    /// list's bodies.
    pub fn read<'a>(
        records: impl Iterator<Item = Result<Record<'a>, PptError>>,
    ) -> Result<TextBody, PptError> {
        let mut out = TextBody {
            kind: text_type::OTHER,
            ..TextBody::default()
        };
        // Each interaction comes before the range of text it covers.
        let mut pending: [Option<Interaction>; 2] = [None, None];
        for record in records {
            let record = record?;
            match record.kind {
                kind::INTERACTIVE_INFO => {
                    if let Some(slot) = pending.get_mut(usize::from(record.instance)) {
                        *slot = Interaction::read(&record)?;
                    }
                }
                kind::TEXT_INTERACTIVE_INFO_ATOM => {
                    let hover = record.instance == 1;
                    if let Some(interaction) = pending[usize::from(hover)].take() {
                        out.links.push(TextLink {
                            begin: record.u32(0)?,
                            end: record.u32(4)?,
                            hover,
                            interaction,
                        });
                    }
                }
                kind::TEXT_HEADER => out.kind = record.u32(0)?,
                kind::OUTLINE_TEXT_REF => {
                    out.outline =
                        Some(usize::try_from(record.i32(0)?).map_err(|_| {
                            PptError::Malformed("an outline reference is negative")
                        })?);
                }
                kind::TEXT_CHARS => {
                    out.chars = record
                        .data
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| u16::from_le_bytes(*c))
                        .collect();
                }
                kind::TEXT_BYTES => out.chars = record.data.iter().map(|&b| b.into()).collect(),
                kind::STYLE_TEXT_PROP => out.styles(&record)?,
                kind::SLIDE_NUMBER_MC => out.field(&record, Field::SlideNumber)?,
                kind::DATE_TIME_MC => {
                    let format = record.bytes::<1>(4)?[0];
                    out.field(&record, Field::DateTime(format))?;
                }
                kind::GENERIC_DATE_MC | kind::RTF_DATE_TIME_MC => {
                    out.field(&record, Field::GenericDate)?;
                }
                kind::HEADER_MC => out.field(&record, Field::Header)?,
                kind::FOOTER_MC => out.field(&record, Field::Footer)?,
                kind::TEXT_SPECIAL_INFO => out.special_info(&record)?,
                kind::TEXT_RULER => out.ruler = Some(Ruler::read(&record)?),
                _ => {}
            }
        }
        Ok(out)
    }

    fn field(&mut self, record: &Record, field: Field) -> Result<(), PptError> {
        let position = record.u32(0)?;
        self.fields.push((position, field));
        Ok(())
    }

    /// Gives each item to the next sequence of character runs that share a
    /// grouping, where the item's place matches it (section 2.9.67).
    pub fn number(&mut self, items: &[ParagraphStyle]) {
        let mut sequences = self.characters.chunk_by(|a, b| a.1.group == b.1.group);
        let mut next = sequences.next();
        for (place, item) in items.iter().enumerate() {
            let Some(sequence) = next else {
                break;
            };
            if place % GROUPS == usize::from(sequence[0].1.group) {
                let count = sequence
                    .iter()
                    .fold(0_u32, |sum, run| sum.saturating_add(run.0));
                self.numbering.push((count, item.clone()));
                next = sequences.next();
            }
        }
    }

    /// The formatting runs, which cover the characters and the closing
    /// paragraph break (section 2.9.44).
    fn styles(&mut self, record: &Record) -> Result<(), PptError> {
        let length = u64::try_from(self.chars.len()).unwrap_or(u64::MAX) + 1;
        let mut fields = Fields::new(record.data);
        let mut covered = 0;
        while covered < length && !fields.is_empty() {
            let count = fields.u32()?;
            let level = fields.u16()?;
            let style = ParagraphStyle::read(&mut fields)?;
            self.paragraphs.push(ParagraphRun {
                count,
                level,
                style,
            });
            covered += u64::from(count);
        }
        let mut covered = 0;
        while covered < length && !fields.is_empty() {
            let count = fields.u32()?;
            let style = CharStyle::read(&mut fields)?;
            self.characters.push((count, style));
            covered += u64::from(count);
        }
        Ok(())
    }

    /// The language of each run (section 2.9.54).
    fn special_info(&mut self, record: &Record) -> Result<(), PptError> {
        let mut fields = Fields::new(record.data);
        while !fields.is_empty() {
            let count = fields.u32()?;
            let mask = fields.u32()?;
            let language = special_exception(&mut fields, mask)?;
            self.languages.push((count, language));
        }
        Ok(())
    }
}
