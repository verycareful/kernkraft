// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The container of an Office Open XML document (ECMA-376 Part 2, Open
//! Packaging Conventions): a ZIP archive (section 7.3) of named parts
//! (section 6.2), the content type of each, and the relationships between
//! them (section 6.5).

mod archive;
pub mod cfb;
mod content_types;
mod error;
mod limits;
mod markup;
mod part;
mod relationships;
mod save;
mod xml;
mod zip;
mod zip_write;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use kernkraft_fs::Progress;

use content_types::ContentTypes;
use zip::Entry;

pub use archive::Archive;
pub use error::OpcError;
pub use limits::Limits;
pub use part::PartName;
pub use relationships::{Relationship, Target};
pub use xml::{Name, NodeId, XmlDoc};

/// The bytes read between two progress reports and cancel polls.
const READ_STEP: u64 = 1024 * 1024;

/// An opened package: the file's bytes and where each entry lies in them.
/// Nothing is unpacked until it is asked for, and what is not changed is saved
/// as it was.
#[derive(Debug, Clone)]
pub struct Package {
    bytes: Vec<u8>,
    /// The archive's entries, in the order of its central directory, then
    /// those added.
    items: Vec<Item>,
    /// The entries that are parts.
    index: BTreeMap<PartName, usize>,
    /// The entry that holds the content types.
    types_at: usize,
    types: ContentTypes,
    /// The archive's comment.
    comment: Vec<u8>,
    limits: Limits,
}

/// One entry of the archive.
#[derive(Debug, Clone)]
struct Item {
    name: String,
    content: Content,
}

#[derive(Debug, Clone)]
enum Content {
    /// As it lies in the file that was read.
    Kept(Entry),
    /// Given since, over the entry `replaced` if there was one.
    Written {
        data: Vec<u8>,
        replaced: Option<Entry>,
    },
}

impl Package {
    /// Reads the file at `path`. Progress is in bytes of the file.
    pub fn open(path: &Path, limits: &Limits, progress: &dyn Progress) -> Result<Self, OpcError> {
        Self::from_bytes(read_file(path, limits, progress)?, limits)
    }

    pub fn from_bytes(bytes: Vec<u8>, limits: &Limits) -> Result<Self, OpcError> {
        if bytes.starts_with(&cfb::SIGNATURE) {
            return Err(refusal(bytes, limits));
        }
        let archive = zip::read(&bytes, limits)?;
        let mut items = Vec::with_capacity(archive.entries.len());
        let mut index = BTreeMap::new();
        let mut types = None;
        for (at, entry) in archive.entries.into_iter().enumerate() {
            if entry.name.eq_ignore_ascii_case(content_types::ENTRY) {
                if types.is_some() {
                    return Err(zip::duplicate(&entry.name));
                }
                let read = ContentTypes::read(&zip::unpack(&bytes, &entry)?, limits)?;
                types = Some((at, read));
            } else if let Some(name) = PartName::of_entry(&entry.name)? {
                if index.insert(name, at).is_some() {
                    return Err(zip::duplicate(&entry.name));
                }
            }
            items.push(Item {
                name: entry.name.clone(),
                content: Content::Kept(entry),
            });
        }
        let Some((types_at, types)) = types else {
            return Err(OpcError::NotAPackage);
        };
        Ok(Self {
            bytes,
            items,
            index,
            types_at,
            types,
            comment: archive.comment,
            limits: *limits,
        })
    }

    /// The parts, in the order of the file.
    pub fn parts(&self) -> impl Iterator<Item = &PartName> {
        let mut parts: Vec<(&usize, &PartName)> =
            self.index.iter().map(|(name, at)| (at, name)).collect();
        parts.sort_unstable_by_key(|(at, _)| **at);
        parts.into_iter().map(|(_, name)| name)
    }

    /// The bytes of one part. A part of the file is unpacked now and checked
    /// against the archive's size and CRC.
    pub fn part(&self, name: &PartName) -> Result<Cow<'_, [u8]>, OpcError> {
        let Some(&at) = self.index.get(name) else {
            return Err(OpcError::Malformed {
                part: name.as_str().to_owned(),
                why: "the package has no such part".to_owned(),
            });
        };
        match &self.items[at].content {
            Content::Kept(entry) => zip::unpack(&self.bytes, entry),
            Content::Written { data, .. } => Ok(Cow::Borrowed(data)),
        }
    }

    /// The unpacked length of a part, without unpacking it.
    pub fn part_size(&self, name: &PartName) -> Option<u64> {
        let &at = self.index.get(name)?;
        Some(match &self.items[at].content {
            Content::Kept(entry) => entry.size,
            Content::Written { data, .. } => data.len() as u64,
        })
    }

    pub fn content_type(&self, name: &PartName) -> Option<&str> {
        self.types.of(name)
    }

    /// The relationships of a part, or of the package itself for `None`, in
    /// the order they are written. A source with no relationships part has
    /// none.
    /// Whether the part `name` was given or changed since the file was read.
    pub fn is_written(&self, name: &PartName) -> bool {
        self.index
            .get(name)
            .is_some_and(|&at| matches!(self.items[at].content, Content::Written { .. }))
    }

    pub fn relationships(&self, of: Option<&PartName>) -> Result<Vec<Relationship>, OpcError> {
        let rels = relationships::part_of(of)?;
        if !self.index.contains_key(&rels) {
            return Ok(Vec::new());
        }
        relationships::read(&self.part(&rels)?, &rels, of, &self.limits)
    }
}

/// Why a compound file cannot be opened as a package: an Office document
/// encrypted with a password is one that holds an `EncryptedPackage` stream
/// (MS-OFFCRYPTO section 2.3.4.4), any other is taken for the old binary
/// format.
fn refusal(bytes: Vec<u8>, limits: &Limits) -> OpcError {
    match cfb::CompoundFile::read(bytes, limits) {
        Ok(file) => match file.stream(&["EncryptedPackage"]) {
            Ok(Some(_)) => OpcError::Encrypted,
            Ok(None) => OpcError::OldOfficeFormat,
            Err(e) => e,
        },
        Err(e) => e,
    }
}

/// The whole file, refused before reading when it is larger than the limit.
fn read_file(path: &Path, limits: &Limits, progress: &dyn Progress) -> Result<Vec<u8>, OpcError> {
    let io = |source| OpcError::Io {
        path: path.to_owned(),
        source,
    };
    const TOO_LARGE: OpcError = OpcError::TooLarge { what: "file size" };
    // Asked before opening: opening a pipe would wait for a writer.
    let found = fs::metadata(path).map_err(io)?;
    if !found.is_file() {
        return Err(OpcError::NotAPackage);
    }
    if found.len() > limits.max_total {
        return Err(TOO_LARGE);
    }
    let mut file = File::open(path).map_err(io)?;
    let mut bytes = Vec::new();
    loop {
        if progress.is_cancelled() {
            return Err(OpcError::Cancelled);
        }
        let got = (&mut file)
            .take(READ_STEP)
            .read_to_end(&mut bytes)
            .map_err(io)?;
        if got == 0 {
            return Ok(bytes);
        }
        if bytes.len() as u64 > limits.max_total {
            return Err(TOO_LARGE);
        }
        progress.report(bytes.len() as u64, found.len(), "read");
    }
}
