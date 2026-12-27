// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The notes master and the slides' notes pages (MS-PPT section 2.5.6;
//! ECMA-376 Part 1, 19.3.1.26 and 19.3.1.27).

use kernkraft_fs::Progress;
use kernkraft_pptx::SlideId;

use super::shapes::Aim;
use super::shapes::Role;
use super::text::{list_levels, Fields};
use super::{Builder, LookAt, Made, Page, COLOUR_MAP, KINDS, NAMESPACES, PROLOG, TREE};
use crate::document::Listed;
use crate::headers::HeadersFooters;
use crate::sheet::Sheet;
use crate::text::text_type;
use crate::PptError;

const MASTER_PART: &str = "/ppt/notesMasters/notesMaster1.xml";

impl<'a, 'b: 'a> Builder<'a, 'b> {
    /// Writes the notes master and each slide's notes page, and returns the
    /// master's part where the presentation has notes.
    pub(super) fn notes(
        &mut self,
        slides: &[(u32, String)],
        progress: &dyn Progress,
    ) -> Result<Option<String>, PptError> {
        let source = self.source;
        if source.notes_master.is_none() && source.notes.iter().all(Option::is_none) {
            return Ok(None);
        }
        self.notes_master()?;
        let mut written = 0;
        for (n, ((id, slide_part), sheet)) in slides.iter().zip(&source.notes).enumerate() {
            if progress.is_cancelled() {
                return Err(PptError::Cancelled);
            }
            let Some(sheet) = sheet else {
                continue;
            };
            let number = u32::try_from(n).unwrap_or(0) + u32::from(source.document.first_number);
            written += 1;
            self.notes_page(sheet, written, number, SlideId(*id), slide_part)?;
        }
        Ok(Some(MASTER_PART.to_owned()))
    }

    fn notes_headers(&self) -> HeadersFooters {
        self.source
            .document
            .notes_headers
            .clone()
            .unwrap_or_default()
    }

    fn notes_fields(&self, number: u32) -> Fields {
        let headers = self.notes_headers();
        Fields {
            slide_number: number,
            footer: headers.footer.unwrap_or_default(),
            header: headers.header.unwrap_or_default(),
            today: headers.today,
            date: headers.date.unwrap_or_default(),
        }
    }

    fn notes_master(&mut self) -> Result<(), PptError> {
        let source = self.source;
        let number = self.masters.len() + 1;
        let empty: &'b Sheet<'a> = &source.no_notes_master;
        let sheet = source.notes_master.as_ref().unwrap_or(empty);
        // The notes text styles are the first main master's.
        let first = source
            .masters
            .iter()
            .find(|(_, _, main)| *main)
            .map(|(_, sheet, _)| sheet);
        let mut look = self.look(sheet);
        if let Some(main) = first {
            look.styles = self.styles(main);
        }
        self.notes_look = look;
        let fields = self.notes_fields(1);
        let Page {
            tree,
            background,
            relations,
            ..
        } = self.page(
            sheet,
            Role::NotesMaster,
            LookAt::Notes,
            &source.no_text,
            fields,
            None,
        )?;
        let shown = source
            .document
            .notes_headers
            .as_ref()
            .map_or_else(String::new, |h| {
                let off = |shown: bool, name: &str| {
                    if shown {
                        String::new()
                    } else {
                        format!(" {name}=\"0\"")
                    }
                };
                format!(
                    "<p:hf{}{}{}{}/>",
                    off(h.header.is_some(), "hdr"),
                    off(h.today.is_some() || h.date.is_some(), "dt"),
                    off(h.footer.is_some(), "ftr"),
                    off(h.number, "sldNum"),
                )
            });
        let style = list_levels(
            &self.notes_look.styles[text_type::NOTES as usize],
            &source.document.fonts,
        );
        let text = format!(
            "{PROLOG}<p:notesMaster {NAMESPACES}><p:cSld>{background}<p:spTree>{TREE}{tree}</p:spTree></p:cSld>{COLOUR_MAP}{shown}<p:notesStyle>{style}</p:notesStyle></p:notesMaster>"
        );
        let theme = format!("/ppt/theme/theme{number}.xml");
        let elements = self.theme(&self.notes_look, number, sheet.scheme.unwrap_or_default());
        self.theme_part(&theme, number, &elements);
        let mut relations = relations.0;
        relations.push(("theme", Aim::Part(theme)));
        self.parts.push(Made {
            name: MASTER_PART.to_owned(),
            content_type: format!("{KINDS}.notesMaster+xml"),
            text,
            relations,
        });
        Ok(())
    }

    fn notes_page(
        &mut self,
        sheet: &'b Sheet<'a>,
        n: usize,
        number: u32,
        slide: SlideId,
        slide_part: &str,
    ) -> Result<(), PptError> {
        let listed: &'b Listed<'a> = &self.source.no_text;
        let fields = self.notes_fields(number);
        let Page {
            tree,
            background,
            mut relations,
            ..
        } = self.page(
            sheet,
            Role::Notes,
            LookAt::Notes,
            listed,
            fields,
            Some(slide),
        )?;
        let name = format!("/ppt/notesSlides/notesSlide{n}.xml");
        let text = format!(
            "{PROLOG}<p:notes {NAMESPACES}><p:cSld>{background}<p:spTree>{TREE}{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
        );
        relations.add("notesMaster", MASTER_PART);
        relations.add("slide", slide_part);
        if let Some(part) = self.parts.iter_mut().find(|p| p.name == slide_part) {
            part.relations.push(("notesSlide", Aim::Part(name.clone())));
        }
        self.parts.push(Made {
            name,
            content_type: format!("{KINDS}.notesSlide+xml"),
            text,
            relations: relations.0,
        });
        Ok(())
    }
}
