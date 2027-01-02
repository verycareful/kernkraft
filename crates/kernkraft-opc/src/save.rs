// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing a package and writing it back. What was not changed goes back as
//! it was, and a file is replaced only by a package that was read again and
//! found to hold what was meant.

use std::borrow::Cow;
use std::path::Path;

use kernkraft_fs::{Expect, FileStamp, NoProgress};
use percent_encoding::{utf8_percent_encode, CONTROLS};

use crate::crypt;
use crate::relationships;
use crate::zip_write::Writer;
use crate::{Content, Item, Limits, OpcError, Package, PartName, Relationship, Target};

impl Package {
    /// A package with no parts, to build a new file in.
    pub fn empty(limits: &Limits) -> Result<Self, OpcError> {
        // ECMA-376 Part 2: the two kinds every package holds.
        let types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
            <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
            <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
            <Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>";
        let mut writer = Writer::default();
        writer.write(b"[Content_Types].xml", types.as_bytes(), None)?;
        Self::from_bytes(writer.finish(&[])?, limits)
    }

    /// Gives the part `name` these bytes and this content type, adding the
    /// part when there is none.
    pub fn set_part(
        &mut self,
        name: PartName,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> Result<(), OpcError> {
        // ECMA-376 Part 2 section 6.2.2.2: brackets and backslashes are in no
        // part name, and no segment ends with a dot.
        let segments = name.as_str().split('/');
        if name.as_str().contains(['[', ']', '\\'])
            || segments.into_iter().any(|s| s.ends_with('.'))
        {
            return Err(OpcError::InvalidEdit {
                why: "not a part name",
            });
        }
        self.types.register(&name, content_type)?;
        if let Some(&at) = self.index.get(&name) {
            let item = &mut self.items[at];
            let replaced = match &item.content {
                Content::Kept(entry) => Some(entry.clone()),
                Content::Written { replaced, .. } => replaced.clone(),
            };
            item.content = Content::Written {
                data: bytes,
                replaced,
            };
        } else {
            // A ZIP item's name is ASCII (section 7.3.3).
            let item_name = name.as_str().trim_start_matches('/');
            self.index.insert(name.clone(), self.items.len());
            self.items.push(Item {
                name: utf8_percent_encode(item_name, CONTROLS).to_string(),
                content: Content::Written {
                    data: bytes,
                    replaced: None,
                },
            });
        }
        Ok(())
    }

    /// Removes a part, its own relationships and its content type. What points
    /// at it stays: the markup that names those relationships is the
    /// caller's.
    pub fn remove_part(&mut self, name: &PartName) {
        let own = relationships::part_of(Some(name)).ok();
        for name in [Some(name.clone()), own].into_iter().flatten() {
            self.types.forget(&name);
            let Some(at) = self.index.remove(&name) else {
                continue;
            };
            self.items.remove(at);
            for later in self.index.values_mut().filter(|later| **later > at) {
                *later -= 1;
            }
            if self.types_at > at {
                self.types_at -= 1;
            }
        }
    }

    /// Adds a relationship from a part, or from the package for `None`, and
    /// gives its new id.
    pub fn relate(
        &mut self,
        from: Option<&PartName>,
        kind: &str,
        target: Target,
    ) -> Result<String, OpcError> {
        if let Some(from) = from {
            if !self.index.contains_key(from) {
                return Err(OpcError::Malformed {
                    part: from.as_str().to_owned(),
                    why: "the package has no such part".to_owned(),
                });
            }
            if relationships::is_part(from) {
                return Err(OpcError::InvalidEdit {
                    why: "a relationships part has no relationships",
                });
            }
        }
        let part = relationships::part_of(from)?;
        let held = self
            .index
            .contains_key(&part)
            .then(|| self.part(&part))
            .transpose()?
            .map(Cow::into_owned);
        let (bytes, id) =
            relationships::add(held.as_deref(), &part, from, kind, &target, &self.limits)?;
        self.set_part(part, relationships::CONTENT_TYPE, bytes)?;
        Ok(id)
    }

    /// Makes the relationships from a part, or from the package for `None`,
    /// those of `wanted`, ids and all. One already there as wanted is left as
    /// written; a part with none wanted and none held gets no part for them.
    pub fn set_relationships(
        &mut self,
        of: Option<&PartName>,
        wanted: &[Relationship],
    ) -> Result<(), OpcError> {
        let held = self.relationships(of)?;
        if held == wanted {
            return Ok(());
        }
        let part = relationships::part_of(of)?;
        let bytes = self
            .index
            .contains_key(&part)
            .then(|| self.part(&part))
            .transpose()?
            .map(Cow::into_owned);
        let bytes = relationships::set(bytes.as_deref(), &part, of, &held, wanted, &self.limits)?;
        self.set_part(part, relationships::CONTENT_TYPE, bytes)
    }

    /// The package as a ZIP archive: its entries in their order, the new ones
    /// after them.
    pub fn to_bytes(&self) -> Result<Vec<u8>, OpcError> {
        let mut writer = Writer::default();
        for (at, item) in self.items.iter().enumerate() {
            let name = item.name.as_bytes();
            match &item.content {
                Content::Kept(entry) if at == self.types_at && self.types.changed() => {
                    let record = &self.bytes[entry.central.clone()];
                    writer.write(name, &self.types.to_bytes(), Some(record))?;
                }
                Content::Kept(entry) => writer.copy(&self.bytes, entry)?,
                Content::Written { data, replaced } => {
                    let record = replaced.as_ref().map(|e| &self.bytes[e.central.clone()]);
                    writer.write(name, data, record)?;
                }
            }
        }
        writer.finish(&self.comment)
    }

    /// Writes the package to `path`, as far as `expect` allows. The bytes are
    /// opened as a package again, compared with what was to be saved and given
    /// to `verify` first: when any of that fails nothing is written. A
    /// protected package is then encrypted, and written only once it decrypts
    /// to the same bytes.
    pub fn save(
        &self,
        path: &Path,
        expect: Expect<'_>,
        verify: &dyn Fn(&Package) -> Result<(), String>,
    ) -> Result<FileStamp, OpcError> {
        let not_verified = |why| OpcError::NotVerified { why };
        let written = Self::from_bytes(self.to_bytes()?, &self.limits)
            .map_err(|e| not_verified(e.to_string()))?;
        self.compare(&written).map_err(not_verified)?;
        verify(&written).map_err(not_verified)?;
        let sealed = match &self.protection {
            None => None,
            Some(password) => {
                let sealed = crypt::encrypt(&written.bytes, password)?;
                let opened = Self::from_bytes_with(
                    sealed.clone(),
                    Some(password),
                    &self.limits,
                    &NoProgress,
                )
                .map_err(|e| not_verified(e.to_string()))?;
                if opened.bytes != written.bytes || opened.integrity_unchecked {
                    return Err(not_verified(
                        "it does not decrypt to what was encrypted".to_owned(),
                    ));
                }
                Some(sealed)
            }
        };
        Ok(kernkraft_fs::write_bytes_atomic(
            path,
            expect,
            sealed.as_deref().unwrap_or(&written.bytes),
        )?)
    }

    /// Whether `written` holds what this package does.
    fn compare(&self, written: &Self) -> Result<(), String> {
        if self.items.len() != written.items.len() {
            return Err("the number of entries differs".to_owned());
        }
        for (at, (meant, found)) in self.items.iter().zip(&written.items).enumerate() {
            let differs = || format!("{} is not as it should be", meant.name);
            let same = match &meant.content {
                Content::Kept(_) if at == self.types_at && self.types.changed() => {
                    let types = Content::Written {
                        data: self.types.to_bytes(),
                        replaced: None,
                    };
                    holds(&self.bytes, &types, &written.bytes, found)
                }
                content => holds(&self.bytes, content, &written.bytes, found),
            };
            if meant.name != found.name || !same {
                return Err(differs());
            }
        }
        for part in self.parts() {
            if self.content_type(part) != written.content_type(part) {
                return Err(format!("{} has another content type", part.as_str()));
            }
        }
        Ok(())
    }
}

/// Whether the entry `found` of the archive in `written` holds what `meant`,
/// an entry of the archive in `source`, does.
pub(crate) fn holds(source: &[u8], meant: &Content, written: &[u8], found: &Item) -> bool {
    let Content::Kept(found) = &found.content else {
        return false;
    };
    match meant {
        Content::Kept(entry) => {
            source[entry.data.clone()] == written[found.data.clone()]
                && (entry.size, entry.crc) == (found.size, found.crc)
        }
        Content::Written { data, .. } => {
            crate::zip::unpack(written, found).is_ok_and(|held| *held == **data)
        }
    }
}
