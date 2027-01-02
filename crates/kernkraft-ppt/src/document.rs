// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The document container (MS-PPT section 2.4.1): the slide size, fonts,
//! text defaults, shape defaults, pictures and the lists of masters and
//! slides.

use std::collections::BTreeMap;

use crate::comments::{self, AuthorIndex};
use crate::drawing::Properties;
use crate::headers::HeadersFooters;
use crate::links::{self, Hyperlink, Sound};
use crate::pp9;
use crate::record::{kind, Record};
use crate::style::{self, CharStyle, LevelStyle, ParagraphStyle, Ruler, TextStyle};
use crate::PptError;

/// The instances of the slide list containers (sections 2.4.14.1 and 3).
const SLIDES: u16 = 0;
const MASTERS: u16 = 1;
const NOTES: u16 = 2;

/// The instance of the document's headers and footers for slides (section
/// 2.4.15.1).
const SLIDE_HEADERS: u16 = 3;
/// The instance of those for notes pages (section 2.4.15.6).
const NOTES_HEADERS: u16 = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Font {
    pub name: String,
    pub charset: u8,
    pub pitch_and_family: u8,
}

/// The text formatting every text starts from.
#[derive(Debug, Clone, Default)]
pub(crate) struct TextDefaults {
    pub character: CharStyle,
    pub paragraph: ParagraphStyle,
    pub ruler: Ruler,
    /// The styles of text in shapes that are no placeholder.
    pub other: TextStyle,
}

impl TextDefaults {
    /// A level of a style with the document's own exceptions under it.
    pub fn level(&self, style: &TextStyle, level: usize) -> LevelStyle {
        let base = LevelStyle {
            paragraph: self.paragraph.clone(),
            character: self.character.clone(),
        };
        style[level.min(style.len() - 1)].over(&base)
    }
}

/// A master or slide as a list names it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Listed<'a> {
    pub persist: u32,
    pub id: u32,
    /// The text bodies of its placeholders, each begun by a text header.
    pub outline: Vec<Vec<Record<'a>>>,
    /// The numbering of those bodies, by their place among them.
    pub numbering: BTreeMap<usize, Vec<ParagraphStyle>>,
}

#[derive(Debug, Clone)]
pub(crate) struct Document<'a> {
    /// The slide's width and height in master units.
    pub width: i32,
    pub height: i32,
    pub notes_width: i32,
    pub notes_height: i32,
    pub first_number: u16,
    /// Title slides show no date, footer or number.
    pub omit_title_places: bool,
    pub fonts: Vec<Font>,
    /// What the file holds that is not carried over, for the user to be told.
    pub left_out: Vec<&'static str>,
    pub text: TextDefaults,
    /// The defaults every shape starts from (MS-ODRAW section 2.2.12).
    pub shape_defaults: Properties,
    /// The blip store: each entry a picture, numbered from one.
    pub pictures: Vec<Record<'a>>,
    pub masters: Vec<Listed<'a>>,
    pub slides: Vec<Listed<'a>>,
    /// The notes pages, each named by its notes id.
    pub notes: Vec<Listed<'a>>,
    /// The persist id of the notes master.
    pub notes_master: Option<u32>,
    pub headers: Option<HeadersFooters>,
    pub notes_headers: Option<HeadersFooters>,
    /// The persist id of the storage holding the macro project.
    pub macros: Option<u32>,
    pub hyperlinks: BTreeMap<u32, Hyperlink>,
    pub sounds: BTreeMap<u32, Sound<'a>>,
    /// What the document keeps of the authors of comments, by name.
    pub comment_authors: BTreeMap<String, AuthorIndex>,
}

impl<'a> Document<'a> {
    pub fn read(container: &Record<'a>) -> Result<Document<'a>, PptError> {
        let atom = container
            .child(kind::DOCUMENT_ATOM)?
            .ok_or(PptError::Malformed("the document has no atom"))?;
        let mut out = Document {
            width: atom.i32(0)?,
            height: atom.i32(4)?,
            notes_width: atom.i32(8)?,
            notes_height: atom.i32(12)?,
            first_number: atom.u16(32)?,
            notes_master: Some(atom.u32(24)?).filter(|&id| id != 0),
            omit_title_places: atom.bytes::<1>(37)?[0] != 0,
            fonts: Vec::new(),
            left_out: Vec::new(),
            text: TextDefaults::default(),
            shape_defaults: Properties::default(),
            pictures: Vec::new(),
            masters: Vec::new(),
            slides: Vec::new(),
            notes: Vec::new(),
            headers: None,
            notes_headers: None,
            macros: None,
            hyperlinks: BTreeMap::new(),
            sounds: BTreeMap::new(),
            comment_authors: BTreeMap::new(),
        };
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::ENVIRONMENT => out.environment(&record)?,
                kind::DRAWING_GROUP => out.drawing_group(&record)?,
                kind::SLIDE_LIST_WITH_TEXT => match record.instance {
                    MASTERS => out.masters = list(&record)?,
                    SLIDES => out.slides = list(&record)?,
                    NOTES => out.notes = list(&record)?,
                    _ => {}
                },
                kind::DOCUMENT_INFO_LIST => {
                    out.macros = macro_project(&record)?;
                    out.comment_authors = comments::authors(&record)?;
                }
                kind::EXTERNAL_OBJECT_LIST => out.hyperlinks = links::hyperlinks(&record)?,
                kind::SOUND_COLLECTION => out.sounds = links::sounds(&record)?,
                kind::NAMED_SHOWS => out.left_out.push("custom shows"),
                kind::HEADERS_FOOTERS if record.instance == SLIDE_HEADERS => {
                    out.headers = Some(HeadersFooters::read(&record)?);
                }
                kind::HEADERS_FOOTERS if record.instance == NOTES_HEADERS => {
                    out.notes_headers = Some(HeadersFooters::read(&record)?);
                }
                _ => {}
            }
        }
        out.outline_numbering(container)?;
        Ok(out)
    }

    fn outline_numbering(&mut self, container: &Record<'a>) -> Result<(), PptError> {
        for record in pp9::extension(container)? {
            let record = record?;
            if record.kind != kind::OUTLINE_TEXT_PROPS_9 {
                continue;
            }
            for entry in pp9::outline_entries(&record)? {
                if let Some(slide) = self.slides.iter_mut().find(|s| s.id == entry.slide) {
                    slide.numbering.insert(entry.text, entry.items);
                }
            }
        }
        Ok(())
    }

    fn environment(&mut self, container: &Record<'a>) -> Result<(), PptError> {
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::FONT_COLLECTION => {
                    for entry in record.children() {
                        let entry = entry?;
                        if entry.kind == kind::FONT_ENTITY {
                            self.fonts.push(font(&entry)?);
                        } else if entry.kind == kind::FONT_EMBED_DATA
                            && !self.left_out.contains(&"embedded fonts")
                        {
                            self.left_out.push("embedded fonts");
                        }
                    }
                }
                kind::TEXT_CF_EXCEPTION => {
                    self.text.character = style::default_character(&record)?;
                }
                kind::TEXT_PF_EXCEPTION => {
                    self.text.paragraph = style::default_paragraph(&record)?;
                }
                kind::DEFAULT_RULER => self.text.ruler = Ruler::read(&record)?,
                kind::TEXT_MASTER_STYLE => self.text.other = style::master_style(&record)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn drawing_group(&mut self, container: &Record<'a>) -> Result<(), PptError> {
        let Some(dgg) = container.child(kind::DGG_CONTAINER)? else {
            return Ok(());
        };
        for record in dgg.children() {
            let record = record?;
            match record.kind {
                kind::FOPT | kind::SECONDARY_FOPT | kind::TERTIARY_FOPT => {
                    self.shape_defaults.read(&record)?;
                }
                kind::BSTORE_CONTAINER => {
                    self.pictures = record.children().collect::<Result<_, _>>()?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// The storage a VBAInfoAtom (section 2.4.11) names, where it says the
/// project holds macros.
fn macro_project(list: &Record) -> Result<Option<u32>, PptError> {
    let Some(info) = list.child(kind::VBA_INFO)? else {
        return Ok(None);
    };
    let Some(atom) = info.child(kind::VBA_INFO_ATOM)? else {
        return Ok(None);
    };
    Ok((atom.u32(4)? != 0).then_some(atom.u32(0)?))
}

/// A font (section 2.9.10): its name of at most 32 UTF-16 units, then its
/// character set, flags and pitch and family.
fn font(record: &Record) -> Result<Font, PptError> {
    let name: Vec<u16> = record
        .bytes::<64>(0)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    Ok(Font {
        name: String::from_utf16_lossy(&name),
        charset: record.bytes::<1>(64)?[0],
        pitch_and_family: record.bytes::<1>(67)?[0],
    })
}

/// A list of masters or slides: each persist atom (section 2.4.14.5), then
/// the text bodies of its placeholders.
fn list<'a>(container: &Record<'a>) -> Result<Vec<Listed<'a>>, PptError> {
    let mut out: Vec<Listed<'a>> = Vec::new();
    for record in container.children() {
        let record = record?;
        if record.kind == kind::SLIDE_PERSIST_ATOM {
            out.push(Listed {
                persist: record.u32(0)?,
                id: record.u32(12)?,
                outline: Vec::new(),
                numbering: BTreeMap::new(),
            });
            continue;
        }
        let Some(listed) = out.last_mut() else {
            continue;
        };
        if record.kind == kind::TEXT_HEADER {
            listed.outline.push(vec![record]);
        } else if let Some(body) = listed.outline.last_mut() {
            body.push(record);
        }
    }
    Ok(out)
}
