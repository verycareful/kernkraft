// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The binary PowerPoint format (MS-PPT, with the drawing records of
//! MS-ODRAW), read into a PresentationML deck. The file is only read: the
//! deck stands for no file until it is saved as a new one.

mod comments;
mod document;
mod drawing;
mod encrypted;
mod error;
mod headers;
mod links;
mod macros;
mod metro;
mod persist;
mod pp9;
mod record;
mod sheet;
mod style;
mod tags;
mod text;
mod write;

use std::fs;
use std::io::Read;
use std::path::Path;

use kernkraft_fs::Progress;
use kernkraft_opc::cfb::CompoundFile;
use kernkraft_opc::{Limits, OpcError};
use kernkraft_pptx::{Deck, OpenOptions, SlideId};

use document::{Document, Listed};
use persist::Persist;
use record::kind;
use sheet::Sheet;

pub use error::PptError;

/// Something of the presentation that the deck does not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotCarried {
    pub slide: Option<SlideId>,
    pub what: String,
}

/// The streams of a presentation (MS-PPT section 2.1).
const CURRENT_USER: &str = "Current User";
const DOCUMENT_STREAM: &str = "PowerPoint Document";
const PICTURES: &str = "Pictures";

/// Reads the presentation at `path` into a deck, with what could not be
/// carried into it.
pub fn read(
    path: &Path,
    options: &OpenOptions,
    progress: &dyn Progress,
) -> Result<(Deck, Vec<NotCarried>), PptError> {
    let file = CompoundFile::read(bytes(path, &options.limits)?, &options.limits)?;
    let stream = |name: &str| -> Result<Option<Vec<u8>>, PptError> { Ok(file.stream(&[name])?) };
    let (Some(current_user), Some(mut document)) =
        (stream(CURRENT_USER)?, stream(DOCUMENT_STREAM)?)
    else {
        return Err(PptError::NotPowerPoint);
    };
    let mut pictures = stream(PICTURES)?.unwrap_or_default();
    let persist = Persist::read(&current_user, &document)?;
    if let Some(session) = persist.session {
        let password = options.password.as_ref().ok_or(PptError::Encrypted)?;
        encrypted::decrypt(&persist, session, password, &mut document, &mut pictures)?;
    }
    let container = persist.record(&document, persist.document, &[kind::DOCUMENT])?;
    let read = Document::read(&container)?;
    let mut masters = Vec::with_capacity(read.masters.len());
    for listed in &read.masters {
        let record =
            persist.record(&document, listed.persist, &[kind::MAIN_MASTER, kind::SLIDE])?;
        let main = record.kind == kind::MAIN_MASTER;
        masters.push((listed.clone(), Sheet::read(&record)?, main));
    }
    // A slide listed a thousand times would be read and written as often.
    let mut listed_once = std::collections::HashSet::new();
    if !read.slides.iter().all(|s| listed_once.insert(s.persist)) {
        return Err(PptError::Malformed("a slide is listed twice"));
    }
    let slides: Vec<(Listed, Sheet)> = read
        .slides
        .iter()
        .map(|listed| {
            if progress.is_cancelled() {
                return Err(PptError::Cancelled);
            }
            let record = persist.record(&document, listed.persist, &[kind::SLIDE])?;
            Ok((listed.clone(), Sheet::read(&record)?))
        })
        .collect::<Result<_, PptError>>()?;
    let notes_master = read
        .notes_master
        .map(|id| {
            let record = persist.record(&document, id, &[kind::NOTES])?;
            Sheet::notes_page(&record)
        })
        .transpose()?;
    // Each slide's notes page, found by the notes id its atom names.
    let notes: Vec<Option<Sheet>> = slides
        .iter()
        .map(|(_, slide)| {
            let listed = slide
                .notes
                .and_then(|id| read.notes.iter().find(|listed| listed.id == id));
            listed
                .map(|listed| {
                    let record = persist.record(&document, listed.persist, &[kind::NOTES])?;
                    Sheet::notes_page(&record)
                })
                .transpose()
        })
        .collect::<Result<_, PptError>>()?;
    let macros = read
        .macros
        .map(|id| {
            let record = persist.record(&document, id, &[kind::OLE_STORAGE])?;
            macros::project(&record, &options.limits)
        })
        .transpose()?;
    let source = write::Source {
        macros,
        document: read,
        masters,
        slides,
        notes_master,
        no_notes_master: Sheet::default(),
        no_text: Listed::default(),
        notes,
        pictures: &pictures,
    };
    let (mut package, lost) = write::package(&source, &options.limits, progress)?;
    // A deck read with a password is saved with it, as the original was.
    if persist.session.is_some() {
        package.set_protection(options.password.clone());
    }
    let deck = Deck::from_package(package, options, progress)?;
    Ok((deck, lost))
}

/// The file's bytes, refused past the limit.
fn bytes(path: &Path, limits: &Limits) -> Result<Vec<u8>, PptError> {
    let io = |source| {
        PptError::Container(OpcError::Io {
            path: path.to_owned(),
            source,
        })
    };
    let found = fs::metadata(path).map_err(io)?;
    if !found.is_file() {
        return Err(PptError::NotPowerPoint);
    }
    let too_large = PptError::Container(OpcError::TooLarge { what: "file size" });
    if found.len() > limits.max_total {
        return Err(too_large);
    }
    let mut out = Vec::new();
    fs::File::open(path)
        .map_err(io)?
        .take(limits.max_total + 1)
        .read_to_end(&mut out)
        .map_err(io)?;
    if out.len() as u64 > limits.max_total {
        return Err(too_large);
    }
    Ok(out)
}
