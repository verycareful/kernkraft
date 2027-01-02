// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The files a slide embeds (`p:oleObj`, ECMA-376 Part 1, 19.3.2.4), taken
//! out as the files they were made from.

use kernkraft_drawing::alternate_children;
use kernkraft_opc::cfb::{self, CompoundFile};
use kernkraft_opc::{Limits, PartName};

use crate::{shapes, xml, Deck, PptxError, SlideId};

/// The stream the object packager keeps a file in (MS-OLEDS 2.3.6).
const PACKAGED: &str = "\u{1}Ole10Native";

/// A file an object of a slide embeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFile {
    /// A name to offer for the file, with no folder in it.
    pub name: String,
    /// The `progId` of the program that made it, empty where none is written.
    pub program: String,
    pub bytes: Vec<u8>,
}

impl Deck {
    /// The file the object `shape` of a slide embeds. A linked object holds
    /// no file, and is refused.
    pub fn embedded_file(&self, id: SlideId, shape: u32) -> Result<EmbeddedFile, PptxError> {
        let part = self.part(self.slide_part(id)?)?;
        let doc = &part.doc;
        let tree = shapes::tree(doc).ok_or(PptxError::BadPosition)?;
        let (found, _) = shapes::find(doc, tree, shape).ok_or(PptxError::NoShape(shape))?;
        let object = xml::a_child(doc, found.node, "graphic")
            .and_then(|g| xml::a_child(doc, g, "graphicData"))
            .and_then(|data| {
                alternate_children(doc, data, &[])
                    .into_iter()
                    .find(|&c| xml::local(doc, c) == "oleObj")
            })
            .ok_or_else(|| PptxError::Unsupported("an object that embeds no file".to_owned()))?;
        let name = xml::related(doc, object, "id")
            .and_then(|related| part.target(related))
            .ok_or_else(|| PptxError::Unsupported("a linked object".to_owned()))?;
        let bytes = self.package.part(name)?.into_owned();
        let program = xml::attr(doc, object, "progId").unwrap_or_default();
        unpack(name, bytes, program, &self.options.limits)
    }
}

/// The file a part holds: the part itself, or what its compound file wraps.
fn unpack(
    part: &PartName,
    bytes: Vec<u8>,
    program: &str,
    limits: &Limits,
) -> Result<EmbeddedFile, PptxError> {
    let file = part.as_str().rsplit('/').next().unwrap_or_default();
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let made = |name: String, bytes| {
        Ok(EmbeddedFile {
            name,
            program: program.to_owned(),
            bytes,
        })
    };
    if !bytes.starts_with(&cfb::SIGNATURE) {
        return made(file.to_owned(), bytes);
    }
    let compound = CompoundFile::read(bytes.clone(), limits)?;
    if let Some(wrapped) = compound.stream(&[PACKAGED])? {
        let (name, data) = packaged(&wrapped)
            .ok_or_else(|| PptxError::Unsupported("a packaged file cut short".to_owned()))?;
        let name = if name.is_empty() {
            format!("{stem}.bin")
        } else {
            name
        };
        return made(name, data);
    }
    if let Some(data) = compound.stream(&["Package"])? {
        let extension = match program {
            p if p.starts_with("Excel.") => "xlsx",
            p if p.starts_with("Word.") => "docx",
            p if p.starts_with("PowerPoint.") => "pptx",
            _ => "bin",
        };
        return made(format!("{stem}.{extension}"), data);
    }
    if program.starts_with("Acro") {
        if let Some(data) = compound.stream(&["CONTENTS"])? {
            return made(format!("{stem}.pdf"), data);
        }
    }
    // The compound file is itself the older programs' document.
    let extension = if compound.is_stream(&["WordDocument"]) {
        "doc"
    } else if compound.is_stream(&["Workbook"]) || compound.is_stream(&["Book"]) {
        "xls"
    } else if compound.is_stream(&["PowerPoint Document"]) {
        "ppt"
    } else {
        "bin"
    };
    made(format!("{stem}.{extension}"), bytes)
}

/// The name and the bytes of the file in an `Ole10Native` stream: its size,
/// two flags, the label and the path it had, a reserved word, the path of a
/// temporary copy behind its length, and the data behind its length.
fn packaged(stream: &[u8]) -> Option<(String, Vec<u8>)> {
    let mut rest = stream.get(6..)?;
    let mut text = || {
        let end = rest.iter().position(|&b| b == 0)?;
        let (text, after) = rest.split_at(end);
        rest = after.get(1..)?;
        Some(String::from_utf8_lossy(text).into_owned())
    };
    let label = text()?;
    let _path = text()?;
    let mut counted = |skip: usize| {
        rest = rest.get(skip..)?;
        let (length, after) = rest.split_first_chunk::<4>()?;
        let length = usize::try_from(u32::from_le_bytes(*length)).ok()?;
        let (held, after) = after.split_at_checked(length)?;
        rest = after;
        Some(held)
    };
    let _temporary = counted(4)?;
    let data = counted(0)?;
    Some((bare_name(&label), data.to_vec()))
}

/// The last part of a path written in a document, without what no file name
/// holds. Empty where nothing usable is left.
fn bare_name(path: &str) -> String {
    let last = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = last
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        // Characters that reorder text can disguise an extension.
        .filter(|c| !matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .collect();
    name.trim_matches(['.', ' ']).to_owned()
}
