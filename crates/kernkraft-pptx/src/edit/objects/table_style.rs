// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The definition of the style a new table names. PowerPoint keeps its built
//! in styles to itself until a deck uses one, then writes it into
//! `tableStyles.xml` (ECMA-376 Part 1, 20.1.4.2); Kern writes it the same way
//! so that it is drawn from the deck here too. The values are those
//! PowerPoint writes for Medium Style 2.

use kernkraft_drawing::table_style;
use kernkraft_opc::{PartName, Target, XmlDoc};

use super::super::slides::graft;
use super::super::{relate, Drafts, EditSession, DRAWING, RELATIONSHIPS};
use super::DEFAULT_TABLE_STYLE;
use crate::xml;
use crate::PptxError;

const CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml";
/// The widths of the thin lines between cells and the thick one by the
/// header and total rows, in EMU (1 and 3 points).
const THIN: u32 = 12_700;
const THICK: u32 = 38_100;
/// How much of the accent the plain and the banded cells keep, in
/// thousandths of a percent.
const PLAIN_TINT: u32 = 20_000;
const BAND_TINT: u32 = 40_000;

fn line(side: &str, width: u32) -> String {
    format!(
        "<a:{side}><a:ln w=\"{width}\" cmpd=\"sng\"><a:solidFill><a:schemeClr val=\"lt1\"/>\
         </a:solidFill></a:ln></a:{side}>"
    )
}

fn fill(accent: &str, tint: Option<u32>) -> String {
    let colour = match tint {
        Some(tint) => {
            format!("<a:schemeClr val=\"{accent}\"><a:tint val=\"{tint}\"/></a:schemeClr>")
        }
        None => format!("<a:schemeClr val=\"{accent}\"/>"),
    };
    format!("<a:fill><a:solidFill>{colour}</a:solidFill></a:fill>")
}

fn text(bold: bool, colour: &str) -> String {
    let bold = if bold { " b=\"on\"" } else { "" };
    format!(
        "<a:tcTxStyle{bold}><a:fontRef idx=\"minor\"><a:prstClr val=\"black\"/></a:fontRef>\
         <a:schemeClr val=\"{colour}\"/></a:tcTxStyle>"
    )
}

fn part(name: &str, text: &str, borders: &str, fill: &str) -> String {
    let borders = match borders {
        "" => "<a:tcBdr/>".to_owned(),
        held => format!("<a:tcBdr>{held}</a:tcBdr>"),
    };
    format!("<a:{name}>{text}<a:tcStyle>{borders}{fill}</a:tcStyle></a:{name}>")
}

/// Medium Style 2 with `accent`.
fn medium_2(id: &str, name: &str, accent: &str) -> String {
    let grid: String = ["left", "right", "top", "bottom", "insideH", "insideV"]
        .iter()
        .map(|side| line(side, THIN))
        .collect();
    let band = fill(accent, Some(BAND_TINT));
    let solid = fill(accent, None);
    let heading = text(true, "lt1");
    let parts = [
        part(
            "wholeTbl",
            &text(false, "dk1"),
            &grid,
            &fill(accent, Some(PLAIN_TINT)),
        ),
        part("band1H", "", "", &band),
        part("band2H", "", "", ""),
        part("band1V", "", "", &band),
        part("band2V", "", "", ""),
        part("lastCol", &heading, "", &solid),
        part("firstCol", &heading, "", &solid),
        part("lastRow", &heading, &line("top", THICK), &solid),
        part("firstRow", &heading, &line("bottom", THICK), &solid),
    ];
    format!(
        "<a:tblStyle styleId=\"{id}\" styleName=\"{name}\">{}</a:tblStyle>",
        parts.concat()
    )
}

/// An empty style list naming the default.
fn list(strict: bool) -> Vec<u8> {
    let drawing = DRAWING[usize::from(strict)];
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <a:tblStyleLst xmlns:a=\"{drawing}\" def=\"{DEFAULT_TABLE_STYLE}\"/>"
    )
    .into_bytes()
}

impl EditSession {
    /// Writes the definition of the default table style into the deck's
    /// style list, making the list where the deck has none.
    pub(super) fn define_table_style(&mut self, drafts: &mut Drafts) -> Result<(), PptxError> {
        let presentation = self.deck.presentation.part.name.clone();
        let draft = self.draft_part(drafts, &presentation)?;
        let strict = xml::is_strict(&draft.doc);
        let found = draft.of_kind("/tableStyles").cloned();
        let styles = match found {
            Some(name) => name,
            None => {
                let folder = presentation
                    .as_str()
                    .rsplit_once('/')
                    .map_or("", |(f, _)| f);
                let name = (0..)
                    .map(|n| match n {
                        0 => format!("{folder}/tableStyles.xml"),
                        n => format!("{folder}/tableStyles{n}.xml"),
                    })
                    .map(|name| PartName::new(&name))
                    .find(|name| match name {
                        Ok(name) => self.deck.package.part(name).is_err(),
                        Err(_) => true,
                    })
                    .ok_or(PptxError::Unsupported("a table style list".to_owned()))??;
                // Written at once, as media are: a save drops it again where
                // an undo takes its relationship away.
                self.deck
                    .package
                    .set_part(name.clone(), CONTENT_TYPE, list(strict))?;
                let kind = format!("{}/tableStyles", RELATIONSHIPS[usize::from(strict)]);
                let draft = self.draft_part(drafts, &presentation)?;
                relate(draft, kind, Target::Part(name.clone()));
                name
            }
        };
        let draft = self.draft_part(drafts, &styles)?;
        let doc: &mut XmlDoc = &mut draft.doc;
        if table_style(doc, DEFAULT_TABLE_STYLE).is_none() {
            let root = doc.root();
            let end = doc.children(root).count();
            let style = medium_2(DEFAULT_TABLE_STYLE, "Medium Style 2 - Accent 1", "accent1");
            graft(doc, root, end, &style)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// The definition is well formed and is read as a style.
    #[test]
    fn the_definition_is_a_table_style() {
        let text = format!(
            "<a:tblStyleLst xmlns:a=\"{}\">{}</a:tblStyleLst>",
            DRAWING[0],
            medium_2(DEFAULT_TABLE_STYLE, "Medium Style 2 - Accent 1", "accent1")
        );
        let doc = XmlDoc::parse(text.into_bytes().into(), &Default::default()).unwrap();
        assert!(table_style(&doc, DEFAULT_TABLE_STYLE).is_some());
    }
}
