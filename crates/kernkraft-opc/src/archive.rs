// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A ZIP archive with no package rules of its own, for containers that are
//! not Office packages, such as EPUB's OCF container (EPUB 3.3 section 4.3).
//! Entry names are compared as written. What is not changed is written back
//! as it was read, within the same limits as a package.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use kernkraft_fs::{Expect, FileStamp, Progress};

use crate::zip_write::Writer;
use crate::{Content, Item, Limits, OpcError};

/// The fixed part of a local header, before the name (APPNOTE).
const LOCAL_HEADER: usize = 30;

#[derive(Debug, Clone)]
pub struct Archive {
    bytes: Vec<u8>,
    /// The entries, in the order of the central directory, then those added.
    items: Vec<Item>,
    index: HashMap<String, usize>,
    comment: Vec<u8>,
    limits: Limits,
}

impl Archive {
    /// Reads the file at `path`. Progress is in bytes of the file.
    pub fn open(path: &Path, limits: &Limits, progress: &dyn Progress) -> Result<Self, OpcError> {
        Self::from_bytes(crate::read_file(path, limits, progress)?, limits)
    }

    pub fn from_bytes(bytes: Vec<u8>, limits: &Limits) -> Result<Self, OpcError> {
        let read = crate::zip::read(&bytes, limits)?;
        let items: Vec<Item> = read
            .entries
            .into_iter()
            .map(|entry| Item {
                name: entry.name.clone(),
                content: Content::Kept(entry),
            })
            .collect();
        Ok(Self {
            index: index(&items),
            bytes,
            items,
            comment: read.comment,
            limits: *limits,
        })
    }

    /// An archive with no entries, to build a new file in.
    pub fn empty(limits: &Limits) -> Self {
        Self {
            bytes: Vec::new(),
            items: Vec::new(),
            index: HashMap::new(),
            comment: Vec::new(),
            limits: *limits,
        }
    }

    /// The entry names, in the order of the archive.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.items.iter().map(|item| item.name.as_str())
    }

    pub fn contains(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    /// The bytes of one entry, unpacked now and checked against the
    /// archive's size and CRC.
    pub fn read(&self, name: &str) -> Result<Cow<'_, [u8]>, OpcError> {
        let Some(&at) = self.index.get(name) else {
            return Err(OpcError::Malformed {
                part: name.to_owned(),
                why: "the archive has no such entry".to_owned(),
            });
        };
        self.unpacked(at)
    }

    fn unpacked(&self, at: usize) -> Result<Cow<'_, [u8]>, OpcError> {
        match &self.items[at].content {
            Content::Kept(entry) => crate::zip::unpack(&self.bytes, entry),
            Content::Written { data, .. } => Ok(Cow::Borrowed(data)),
        }
    }

    /// Gives the entry `name` these bytes, adding it when there is none.
    pub fn set(&mut self, name: &str, data: Vec<u8>) {
        if let Some(&at) = self.index.get(name) {
            let item = &mut self.items[at];
            let replaced = match &item.content {
                Content::Kept(entry) => Some(entry.clone()),
                Content::Written { replaced, .. } => replaced.clone(),
            };
            item.content = Content::Written { data, replaced };
        } else {
            self.index.insert(name.to_owned(), self.items.len());
            self.items.push(Item {
                name: name.to_owned(),
                content: Content::Written {
                    data,
                    replaced: None,
                },
            });
        }
    }

    pub fn remove(&mut self, name: &str) {
        if let Some(at) = self.index.remove(name) {
            self.items.remove(at);
            self.index = index(&self.items);
        }
    }

    /// The order the entries are written in: `first` leads.
    fn order(&self, first: Option<&str>) -> (Vec<usize>, bool) {
        let lead = first.and_then(|name| self.index.get(name).copied());
        let order = lead
            .into_iter()
            .chain((0..self.items.len()).filter(|at| Some(*at) != lead))
            .collect();
        (order, lead.is_some())
    }

    /// The archive as bytes. The entry `first`, when there is one, is written
    /// first and stored without an extra field.
    pub fn to_bytes(&self, first: Option<&str>) -> Result<Vec<u8>, OpcError> {
        let mut writer = Writer::default();
        let (order, led) = self.order(first);
        for (place, at) in order.into_iter().enumerate() {
            let item = &self.items[at];
            let name = item.name.as_bytes();
            let lead = led && place == 0;
            match &item.content {
                Content::Kept(entry) => {
                    // Stored, with a local header that is only its name.
                    let plain = !entry.deflated
                        && entry.data.start - entry.local.start == LOCAL_HEADER + name.len();
                    if lead && !plain {
                        let record = &self.bytes[entry.central.clone()];
                        writer.store(name, &self.unpacked(at)?, Some(record))?;
                    } else {
                        writer.copy(&self.bytes, entry)?;
                    }
                }
                Content::Written { data, replaced } => {
                    let record = replaced.as_ref().map(|e| &self.bytes[e.central.clone()]);
                    if lead {
                        writer.store(name, data, record)?;
                    } else {
                        writer.write(name, data, record)?;
                    }
                }
            }
        }
        writer.finish(&self.comment)
    }

    /// Writes the archive to `path`, as far as `expect` allows. The bytes are
    /// read as an archive again, compared with what was to be saved and given
    /// to `verify` first: when any of that fails nothing is written.
    pub fn save(
        &self,
        path: &Path,
        expect: Expect<'_>,
        first: Option<&str>,
        verify: &dyn Fn(&Archive) -> Result<(), String>,
    ) -> Result<FileStamp, OpcError> {
        let not_verified = |why| OpcError::NotVerified { why };
        let written = Self::from_bytes(self.to_bytes(first)?, &self.limits)
            .map_err(|e| not_verified(e.to_string()))?;
        self.compare(&written, first).map_err(not_verified)?;
        verify(&written).map_err(not_verified)?;
        Ok(kernkraft_fs::write_bytes_atomic(
            path,
            expect,
            &written.bytes,
        )?)
    }

    /// Whether `written` holds what this archive does.
    fn compare(&self, written: &Self, first: Option<&str>) -> Result<(), String> {
        if self.items.len() != written.items.len() {
            return Err("the number of entries differs".to_owned());
        }
        let (order, _) = self.order(first);
        for (at, found) in order.into_iter().zip(&written.items) {
            let meant = &self.items[at];
            let mut same = crate::save::holds(&self.bytes, &meant.content, &written.bytes, found);
            // A lead entry that was rewritten is stored where it was packed:
            // what it holds is compared instead.
            if !same && matches!(&meant.content, Content::Kept(entry) if entry.deflated) {
                let held = Content::Written {
                    data: self.unpacked(at).map_err(|e| e.to_string())?.into_owned(),
                    replaced: None,
                };
                same = crate::save::holds(&self.bytes, &held, &written.bytes, found);
            }
            if meant.name != found.name || !same {
                return Err(format!("{} is not as it should be", meant.name));
            }
        }
        Ok(())
    }
}

fn index(items: &[Item]) -> HashMap<String, usize> {
    items
        .iter()
        .enumerate()
        .map(|(at, item)| (item.name.clone(), at))
        .collect()
}
