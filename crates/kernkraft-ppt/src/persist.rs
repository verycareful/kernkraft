// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Where each persist object lies. A save may append only what changed, so
//! the user edits are followed from the newest back and the newest offset of
//! each object wins (MS-PPT section 2.1.2).

use std::collections::{BTreeMap, HashSet};

use kernkraft_opc::OpcError;

use crate::record::{kind, Fields, Record};
use crate::PptError;

/// `headerToken` of the Current User atom (MS-PPT section 2.3.2).
const PLAIN_TOKEN: u32 = 0xE391_C05F;
const ENCRYPTED_TOKEN: u32 = 0xF3D1_C4DF;

/// Where `headerToken` and `offsetToCurrentEdit` lie in the atom.
const TOKEN_AT: usize = 4;
const CURRENT_EDIT_AT: usize = 8;

/// Where the fields of a UserEditAtom lie (section 2.3.3); a longer atom
/// names an encryption session.
const LAST_EDIT_AT: usize = 8;
const DIRECTORY_AT: usize = 12;
const DOCUMENT_ID_AT: usize = 16;
const PLAIN_EDIT_LEN: usize = 28;
/// The persist id of the encryption session, where a longer atom names one.
const SESSION_AT: usize = 28;

pub(crate) struct Persist {
    /// Each persist object's offset in the document stream.
    offsets: BTreeMap<u32, u32>,
    /// The persist id of the document container.
    pub document: u32,
    /// The persist id of the CryptSession10Container of an encrypted file.
    pub session: Option<u32>,
}

/// The most directory entries all edits together may hold: an id has 20 bits
/// (section 2.3.5), and few files rewrite every object four times over.
const MOST_ENTRIES: usize = 4 << 20;

impl Persist {
    pub fn read(current_user: &[u8], stream: &[u8]) -> Result<Persist, PptError> {
        let current = Record::at(current_user, 0)?;
        if current.kind != kind::CURRENT_USER {
            return Err(PptError::NotPowerPoint);
        }
        // PowerPoint 2002 writes the plain token for an encrypted file too,
        // so it is the session below that tells.
        let token = current.u32(TOKEN_AT)?;
        if token != PLAIN_TOKEN && token != ENCRYPTED_TOKEN {
            return Err(PptError::NotPowerPoint);
        }
        let mut at = current.u32(CURRENT_EDIT_AT)?;
        let mut offsets = BTreeMap::new();
        let mut document = None;
        let mut named = None;
        let mut read = HashSet::new();
        let mut entries = 0;
        loop {
            let edit = read_at(stream, at, kind::USER_EDIT)?;
            if document.is_none() {
                document = Some(edit.u32(DOCUMENT_ID_AT)?);
                if edit.data.len() > PLAIN_EDIT_LEN {
                    named = Some(edit.u32(SESSION_AT)?).filter(|&id| id != 0);
                }
            }
            // Every edit may name one large directory: it is read once.
            let at_directory = edit.u32(DIRECTORY_AT)?;
            if read.insert(at_directory) {
                let directory = read_at(stream, at_directory, kind::PERSIST_DIRECTORY)?;
                add_entries(&directory, &mut offsets, &mut entries)?;
            }
            let previous = edit.u32(LAST_EDIT_AT)?;
            if previous == 0 {
                break;
            }
            // Each earlier edit lies before the one that names it, so the
            // walk ends.
            if previous >= at {
                return Err(PptError::Malformed("the edits do not lead back"));
            }
            at = previous;
        }
        let document = document.ok_or(PptError::Malformed("it has no user edit"))?;
        let mut out = Persist {
            offsets,
            document,
            session: None,
        };
        out.session = named.filter(|&id| out.record(stream, id, &[kind::CRYPT_SESSION]).is_ok());
        // No password opens a file that names no session.
        if token == ENCRYPTED_TOKEN && out.session.is_none() {
            return Err(PptError::Container(OpcError::UnsupportedEncryption {
                what: "a presentation that names no encryption session".to_owned(),
            }));
        }
        Ok(out)
    }

    /// Each persist object's id and offset.
    pub fn objects(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.offsets.iter().map(|(&id, &offset)| (id, offset))
    }

    /// The record of a persist object, whose kind is one of `kinds`.
    pub fn record<'a>(
        &self,
        stream: &'a [u8],
        id: u32,
        kinds: &[u16],
    ) -> Result<Record<'a>, PptError> {
        let offset = *self
            .offsets
            .get(&id)
            .ok_or(PptError::Malformed("an object is named that is not there"))?;
        let record = Record::at(stream, offset as usize)?;
        if kinds.contains(&record.kind) {
            Ok(record)
        } else {
            Err(PptError::Malformed("an object is not of the kind named"))
        }
    }
}

fn read_at(stream: &[u8], offset: u32, wanted: u16) -> Result<Record<'_>, PptError> {
    let record = Record::at(stream, offset as usize)?;
    if record.kind == wanted {
        Ok(record)
    } else {
        Err(PptError::Malformed("the edits point at the wrong records"))
    }
}

/// A directory's entries (sections 2.3.4 to 2.3.6). Edits are read newest
/// first, so an id already held keeps its offset.
fn add_entries(
    directory: &Record,
    offsets: &mut BTreeMap<u32, u32>,
    entries: &mut usize,
) -> Result<(), PptError> {
    let mut fields = Fields::new(directory.data);
    while !fields.is_empty() {
        let head = fields.u32()?;
        let first = head & 0x000F_FFFF;
        let count = head >> 20;
        *entries += count as usize;
        if *entries > MOST_ENTRIES {
            return Err(PptError::Malformed("it lists too many objects"));
        }
        for n in 0..count {
            let offset = fields.u32()?;
            offsets.entry(first + n).or_insert(offset);
        }
    }
    Ok(())
}
