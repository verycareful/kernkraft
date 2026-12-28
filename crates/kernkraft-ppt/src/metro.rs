// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The newer copy of a shape that PowerPoint 2007 and later keep beside its
//! records: `metroBlob` (MS-ODRAW section 2.3.4.41), a small package holding
//! the shape as DrawingML. Two things the records cannot always say are taken
//! from it, the indents and the letter spacing of its paragraphs, and only
//! where its words are the records' words. The records decide the rest.

use std::sync::Arc;

use kernkraft_opc::{Archive, Limits, NodeId, XmlDoc};

use crate::text::TextBody;

pub(crate) const METRO_BLOB: u16 = 0x03A9;
const SHAPE_PART: &str = "drs/shapexml.xml";
const PARAGRAPH: u16 = 0x000D;
const LINE: u16 = 0x000B;

/// What the copy adds to a text.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Kept {
    /// The left margin and first line indent of each paragraph, in EMU.
    pub places: Vec<(Option<i64>, Option<i64>)>,
    /// The letter spacing of each character, breaks included, in hundredths of
    /// a point.
    pub spacing: Vec<i32>,
}

/// The copy cannot be opened or parsed.
pub(crate) struct Unreadable;

/// One paragraph of the copy: its place, and each character with its letter
/// spacing, `None` for a field, which the records hold as one character.
struct Paragraph {
    place: (Option<i64>, Option<i64>),
    characters: Vec<(Option<u16>, i32)>,
}

fn child(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    doc.children(node).find(|&c| doc.name(c).local == name)
}

fn number<T: std::str::FromStr>(doc: &XmlDoc, node: Option<NodeId>, name: &str) -> Option<T> {
    doc.attr(node?, None, name)?.parse().ok()
}

fn paragraph(doc: &XmlDoc, node: NodeId) -> Paragraph {
    let properties = child(doc, node, "pPr");
    let mut characters = Vec::new();
    for run in doc.children(node) {
        let spacing = number(doc, child(doc, run, "rPr"), "spc").unwrap_or(0);
        match doc.name(run).local {
            "r" => {
                let text = child(doc, run, "t")
                    .map(|t| doc.text(t))
                    .unwrap_or_default();
                characters.extend(text.encode_utf16().map(|u| (Some(u), spacing)));
            }
            "br" => characters.push((Some(LINE), spacing)),
            "fld" => characters.push((None, spacing)),
            _ => {}
        }
    }
    Paragraph {
        place: (
            number(doc, properties, "marL"),
            number(doc, properties, "indent"),
        ),
        characters,
    }
}

/// What `blob` adds to `body`: nothing where it holds no text or other words.
pub(crate) fn read(
    blob: &[u8],
    body: &TextBody,
    limits: &Limits,
) -> Result<Option<Kept>, Unreadable> {
    let archive = Archive::from_bytes(blob.to_vec(), limits).map_err(|_| Unreadable)?;
    if !archive.contains(SHAPE_PART) {
        return Ok(None);
    }
    let bytes = archive.read(SHAPE_PART).map_err(|_| Unreadable)?;
    let doc = XmlDoc::parse(Arc::from(bytes.into_owned()), limits).map_err(|_| Unreadable)?;
    let Some(text) = child(&doc, doc.root(), "txBody") else {
        return Ok(None);
    };
    let copy: Vec<Paragraph> = doc
        .children(text)
        .filter(|&c| doc.name(c).local == "p")
        .map(|p| paragraph(&doc, p))
        .collect();
    Ok(matched(&copy, body))
}

/// The copy laid over the records, where they agree character for character.
fn matched(copy: &[Paragraph], body: &TextBody) -> Option<Kept> {
    let words: Vec<&[u16]> = body.chars.split(|&c| c == PARAGRAPH).collect();
    if words.len() != copy.len() {
        return None;
    }
    let is_field = |at: usize| {
        body.fields
            .iter()
            .any(|(p, _)| usize::try_from(*p).is_ok_and(|p| p == at))
    };
    let mut kept = Kept::default();
    let mut at = 0;
    for (theirs, ours) in copy.iter().zip(words) {
        let same = theirs.characters.len() == ours.len()
            && theirs.characters.iter().zip(ours).enumerate().all(
                |(n, (&(character, _), &record))| {
                    character.map_or_else(|| is_field(at + n), |c| c == record)
                },
            );
        if !same {
            return None;
        }
        kept.places.push(theirs.place);
        kept.spacing
            .extend(theirs.characters.iter().map(|&(_, spacing)| spacing));
        // The break that closes the paragraph.
        kept.spacing.push(0);
        at += ours.len() + 1;
    }
    Some(kept)
}
