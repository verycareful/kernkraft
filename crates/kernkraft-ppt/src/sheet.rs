// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A slide, title master or main master (MS-PPT sections 2.5.1 and 2.5.3).

use crate::drawing::Drawing;
use crate::headers::HeadersFooters;
use crate::pp9;
use crate::record::{kind, Record};
use crate::style::{self, TextStyle};
use crate::text::text_type;
use crate::PptError;

/// The eight colours of a scheme, as RGB (sections 2.5.14 and 2.12.1).
pub(crate) type Scheme = [[u8; 3]; 8];

/// Places in a [`Scheme`] (section 2.12.2).
pub(crate) mod scheme_slot {
    pub const BACKGROUND: usize = 0;
    pub const TEXT: usize = 1;
    pub const SHADOW: usize = 2;
    pub const TITLE: usize = 3;
    pub const FILL: usize = 4;
    pub const ACCENT: usize = 5;
    pub const LINK: usize = 6;
    pub const FOLLOWED_LINK: usize = 7;
}

/// The instance of a slide's own colour scheme (section 2.5.14).
const SLIDE_SCHEME: u16 = 1;

/// `SlideFlags` (section 2.5.11).
const MASTER_OBJECTS: u16 = 1 << 0;
const MASTER_SCHEME: u16 = 1 << 1;
const MASTER_BACKGROUND: u16 = 1 << 2;

/// `fHidden` of SlideShowSlideInfoAtom (section 2.6.6), and where its flags
/// lie.
const HIDDEN: u16 = 1 << 2;
const SHOW_FLAGS_AT: usize = 10;
/// Where `effectType` lies, 0 for a cut and for no transition.
const EFFECT_AT: usize = 9;

#[derive(Debug, Clone, Default)]
pub(crate) struct Sheet<'a> {
    /// `SlideLayoutType` (section 2.13.25).
    pub layout: u32,
    pub master_id: u32,
    pub follows_objects: bool,
    pub follows_scheme: bool,
    pub follows_background: bool,
    pub scheme: Option<Scheme>,
    pub drawing: Drawing<'a>,
    pub hidden: bool,
    /// A transition plays into the slide.
    pub transition: bool,
    /// The notes id of the slide's notes page.
    pub notes: Option<u32>,
    pub headers: Option<HeadersFooters>,
    /// A main master's styles by text type (section 2.9.35).
    pub styles: [Option<TextStyle>; text_type::COUNT],
}

impl<'a> Sheet<'a> {
    pub fn read(container: &Record<'a>) -> Result<Sheet<'a>, PptError> {
        let atom = container
            .child(kind::SLIDE_ATOM)?
            .ok_or(PptError::Malformed("a slide has no atom"))?;
        let flags = atom.u16(20)?;
        let mut out = Sheet {
            layout: atom.u32(0)?,
            master_id: atom.u32(12)?,
            notes: Some(atom.u32(16)?).filter(|&id| id != 0),
            follows_objects: flags & MASTER_OBJECTS != 0,
            follows_scheme: flags & MASTER_SCHEME != 0,
            follows_background: flags & MASTER_BACKGROUND != 0,
            ..Sheet::default()
        };
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::DRAWING => out.drawing = Drawing::read(&record)?,
                kind::COLOR_SCHEME if record.instance == SLIDE_SCHEME => {
                    out.scheme = Some(scheme(&record)?);
                }
                kind::SLIDE_SHOW_SLIDE_INFO => {
                    out.hidden = record.u16(SHOW_FLAGS_AT)? & HIDDEN != 0;
                    out.transition = record.bytes::<1>(EFFECT_AT)?[0] != 0;
                }
                kind::HEADERS_FOOTERS => out.headers = Some(HeadersFooters::read(&record)?),
                kind::TEXT_MASTER_STYLE => {
                    let style = style::master_style(&record)?;
                    if let Some(slot) = out.styles.get_mut(usize::from(record.instance)) {
                        *slot = Some(style);
                    }
                }
                _ => {}
            }
        }
        for record in pp9::extension(container)? {
            let record = record?;
            if record.kind != kind::TEXT_MASTER_STYLE_9 {
                continue;
            }
            if let Some(slot) = out.styles.get_mut(usize::from(record.instance)) {
                pp9::master_style(&record, slot.get_or_insert_default())?;
            }
        }
        Ok(out)
    }
}

impl<'a> Sheet<'a> {
    /// A notes page or the notes master (section 2.5.6).
    pub fn notes_page(container: &Record<'a>) -> Result<Sheet<'a>, PptError> {
        let atom = container
            .child(kind::NOTES_ATOM)?
            .ok_or(PptError::Malformed("a notes page has no atom"))?;
        let flags = atom.u16(4)?;
        let mut out = Sheet {
            follows_objects: flags & MASTER_OBJECTS != 0,
            follows_scheme: flags & MASTER_SCHEME != 0,
            follows_background: flags & MASTER_BACKGROUND != 0,
            ..Sheet::default()
        };
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::DRAWING => out.drawing = Drawing::read(&record)?,
                kind::COLOR_SCHEME if record.instance == SLIDE_SCHEME => {
                    out.scheme = Some(scheme(&record)?);
                }
                _ => {}
            }
        }
        Ok(out)
    }
}

fn scheme(record: &Record) -> Result<Scheme, PptError> {
    let mut out = Scheme::default();
    for (n, colour) in out.iter_mut().enumerate() {
        let [r, g, b, _] = record.bytes::<4>(n * 4)?;
        *colour = [r, g, b];
    }
    Ok(out)
}
