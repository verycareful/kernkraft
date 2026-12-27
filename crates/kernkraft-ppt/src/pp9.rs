// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What PowerPoint 2000 and later keep beside the older records, in
//! programmable tags named `___PPT9` (MS-PPT sections 2.7.18 and 2.9.60 to
//! 2.9.68). Of it, automatic numbering is read.

use crate::record::{kind, Fields, Record, Records};
use crate::style::{ParagraphStyle, TextStyle};
use crate::text::special_exception;
use crate::PptError;

const TAG: &str = "___PPT9";

/// The records of a container's `___PPT9` tag, none where it has no such tag.
pub(crate) fn extension<'a>(container: &Record<'a>) -> Result<Records<'a>, PptError> {
    if let Some(tags) = container.child(kind::PROG_TAGS)? {
        for tag in tags.children() {
            let tag = tag?;
            if tag.kind != kind::PROG_BINARY_TAG {
                continue;
            }
            let named = tag.child(kind::CSTRING)?.is_some_and(|name| {
                name.data
                    .iter()
                    .copied()
                    .eq(TAG.encode_utf16().flat_map(u16::to_le_bytes))
            });
            if let (true, Some(blob)) = (named, tag.child(kind::BINARY_TAG_DATA)?) {
                return Ok(Records::of(blob.data));
            }
        }
    }
    Ok(Records::of(&[]))
}

/// The bits of `PFMasks` that a `TextPFException9` uses (section 2.9.21).
mod pf {
    pub const BULLET_BLIP: u32 = 1 << 23;
    pub const BULLET_SCHEME: u32 = 1 << 24;
    pub const BULLET_HAS_SCHEME: u32 = 1 << 25;
}

/// The bit of `CFMasks` that a `TextCFException9` uses (section 2.9.15).
const PP10_EXTENSION: u32 = 1 << 20;

/// A `TextPFException9` (section 2.9.26): whether the paragraph is numbered,
/// and how.
fn paragraph(fields: &mut Fields) -> Result<ParagraphStyle, PptError> {
    let mask = fields.u32()?;
    let mut out = ParagraphStyle::default();
    if mask & pf::BULLET_BLIP != 0 {
        fields.u16()?;
    }
    if mask & pf::BULLET_HAS_SCHEME != 0 {
        out.numbered = Some(fields.u16()? != 0);
    }
    if mask & pf::BULLET_SCHEME != 0 {
        out.scheme = Some((fields.u16()?, fields.u16()?));
    }
    Ok(out)
}

/// A `TextCFException9` (section 2.9.17), which nothing is taken from.
fn character(fields: &mut Fields) -> Result<(), PptError> {
    if fields.u32()? & PP10_EXTENSION != 0 {
        fields.u32()?;
    }
    Ok(())
}

/// The numbering items of a StyleTextProp9Atom (section 2.9.68).
pub(crate) fn style_items(record: &Record) -> Result<Vec<ParagraphStyle>, PptError> {
    let mut fields = Fields::new(record.data);
    let mut out = Vec::new();
    while !fields.is_empty() {
        out.push(paragraph(&mut fields)?);
        character(&mut fields)?;
        let mask = fields.u32()?;
        special_exception(&mut fields, mask)?;
    }
    Ok(out)
}

/// Lays a TextMasterStyle9Atom's numbering (section 2.9.37) over the levels
/// of a text type's style.
pub(crate) fn master_style(record: &Record, style: &mut TextStyle) -> Result<(), PptError> {
    let mut fields = Fields::new(record.data);
    let count = usize::from(fields.u16()?);
    for level in style.iter_mut().take(count) {
        level.paragraph = paragraph(&mut fields)?.over(&level.paragraph);
        character(&mut fields)?;
    }
    Ok(())
}

/// The numbering of one of the slide list's texts.
pub(crate) struct Outline {
    pub slide: u32,
    /// The text's place among the slide's texts.
    pub text: usize,
    pub items: Vec<ParagraphStyle>,
}

/// The entries of an OutlineTextProps9Container (sections 2.9.60 to 2.9.62).
pub(crate) fn outline_entries(container: &Record) -> Result<Vec<Outline>, PptError> {
    let mut out = Vec::new();
    let mut header = None;
    for record in container.children() {
        let record = record?;
        match record.kind {
            kind::OUTLINE_TEXT_HEADER_9 => {
                header = Some((record.u32(0)?, usize::from(record.instance)));
            }
            kind::STYLE_TEXT_PROP_9 => {
                if let Some((slide, text)) = header.take() {
                    out.push(Outline {
                        slide,
                        text,
                        items: style_items(&record)?,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(out)
}
