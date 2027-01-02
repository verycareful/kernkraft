// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Opening a deck, whatever its format. One in the old binary format is read
//! into a new deck, and its file is kept from being written.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use kernkraft_fs::Progress;
use kernkraft_pdf_engine::WireError;
use kernkraft_ppt::PptError;
use kernkraft_pptx::{Deck, OpcError, OpenOptions, PptxError};
use serde_json::{json, Value};

/// The file an old presentation was read from.
pub(crate) struct Original(PathBuf);

impl Original {
    /// Refuses a save to the original, by whatever name it is given.
    pub fn refuse(&self, path: &Path) -> Result<(), WireError> {
        let identity = |p: &Path| fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
        let same = path == self.0 || identity(path).is_some_and(|it| Some(it) == identity(&self.0));
        if same {
            return Err(WireError::new(
                "Unsupported",
                "the old presentation this deck came from is never written: save a new file",
            ));
        }
        Ok(())
    }
}

pub(crate) struct Opened {
    pub deck: Deck,
    pub original: Option<Original>,
    /// What an old presentation held that the deck does not.
    pub not_carried: Vec<Value>,
}

pub(crate) fn open(
    path: &Path,
    options: &OpenOptions,
    progress: &dyn Progress,
) -> Result<Opened, WireError> {
    let refused = match Deck::open(path, options, progress) {
        Ok(deck) => {
            return Ok(Opened {
                deck,
                original: None,
                not_carried: Vec::new(),
            })
        }
        Err(refused @ PptxError::Package(OpcError::OldOfficeFormat)) => refused,
        Err(error) => return Err(crate::wire(&error)),
    };
    let (deck, lost) = kernkraft_ppt::read(path, options, progress).map_err(|error| {
        match error {
            // Another kind of old Office file.
            PptError::NotPowerPoint => crate::wire(&refused),
            PptError::Container(e) => crate::wire(&PptxError::Package(e)),
            PptError::Deck(e) => crate::wire(&e),
            PptError::Encrypted => crate::wire(&PptxError::Package(OpcError::Encrypted)),
            PptError::Cancelled => crate::wire(&PptxError::Cancelled),
            PptError::Malformed(_) => WireError::new("Malformed", error.to_string()),
        }
    })?;
    let not_carried = lost
        .into_iter()
        .map(|l| json!({ "slide": l.slide.map(|s| s.0), "what": l.what }))
        .collect();
    Ok(Opened {
        deck,
        original: Some(Original(path.to_owned())),
        not_carried,
    })
}
