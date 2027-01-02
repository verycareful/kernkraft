// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a compound file. Every chain and tree is followed with a bound, so
//! a file that loops or points outside itself ends in an error.

use std::cmp::Ordering;

use crate::{Limits, OpcError};

use super::*;

/// A compound file in memory: its allocation tables and directory are read
/// and checked, streams are copied out when asked for.
pub struct CompoundFile {
    bytes: Vec<u8>,
    sector: usize,
    /// Sectors the file holds, a short last one included.
    sectors: usize,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    /// The root's stream, which short streams are cut from.
    mini_stream: Vec<u8>,
    entries: Vec<Entry>,
    version: u16,
    root_class: [u8; CLASS_LEN],
}

#[derive(Debug)]
struct Entry {
    name: String,
    kind: u8,
    start: u32,
    size: u64,
    /// Its siblings and, for a storage, the top of its children's tree, as
    /// the directory names them.
    left: u32,
    right: u32,
    child: u32,
    meta: [u8; STORAGE_META_LEN],
    /// A storage's entries, in the order of [`sibling_order`].
    children: Vec<usize>,
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, OpcError> {
    bytes
        .get(at..at + 2)
        .and_then(|b| b.try_into().ok())
        .map(u16::from_le_bytes)
        .ok_or_else(|| malformed("a field lies outside the file"))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, OpcError> {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| malformed("a field lies outside the file"))
}

fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
}

/// The sectors of the chain that starts at `start`, at most as many as `table`
/// names: a longer chain loops.
fn chain(table: &[u32], start: u32) -> Result<Vec<usize>, OpcError> {
    let mut out = Vec::new();
    let mut at = start;
    while at != END_OF_CHAIN {
        let number = usize::try_from(at)
            .ok()
            .filter(|&n| at <= MAX_SECTOR && n < table.len())
            .ok_or_else(|| malformed("a sector chain leaves the allocation table"))?;
        if out.len() >= table.len() {
            return Err(malformed("a sector chain loops"));
        }
        out.push(number);
        at = table[number];
    }
    Ok(out)
}

impl CompoundFile {
    pub fn read(bytes: Vec<u8>, limits: &Limits) -> Result<Self, OpcError> {
        if bytes.len() as u64 > limits.max_total {
            return Err(OpcError::TooLarge { what: "file size" });
        }
        if !bytes.starts_with(&SIGNATURE) || bytes.len() < HEADER_LEN {
            return Err(malformed("it has no whole header"));
        }
        if u16_at(&bytes, BYTE_ORDER)? != LITTLE_ENDIAN {
            return Err(malformed("its byte order mark is not little-endian"));
        }
        let version = u16_at(&bytes, MAJOR_VERSION)?;
        let shift = u16_at(&bytes, SECTOR_SHIFT)?;
        if !VERSIONS.contains(&(version, shift)) {
            return Err(malformed("its version and sector size do not agree"));
        }
        if u16_at(&bytes, MINI_SHIFT)? != MINI_SHIFT_VALUE
            || u64::from(u32_at(&bytes, CUTOFF_FIELD)?) != CUTOFF
        {
            return Err(malformed(
                "its mini stream sizes are not the specified ones",
            ));
        }
        let sector = 1usize << shift;
        // The header fills the first sector.
        let sectors = bytes.len().saturating_sub(sector).div_ceil(sector);
        let mut file = CompoundFile {
            bytes,
            sector,
            sectors,
            fat: Vec::new(),
            mini_fat: Vec::new(),
            mini_stream: Vec::new(),
            entries: Vec::new(),
            version,
            root_class: [0; CLASS_LEN],
        };
        file.fat = file.read_fat()?;
        // Every sector the FAT holds in use lies in the file (section 2.3), so
        // a file cut short is known here.
        if file
            .fat
            .iter()
            .enumerate()
            .any(|(number, &next)| next != FREE && number >= file.sectors)
        {
            return Err(malformed("it is cut short"));
        }
        file.entries = file.read_directory(version, limits)?;
        let first = u32_at(&file.bytes, FIRST_DIRECTORY)? as usize;
        file.root_class = file
            .sector_at(first)?
            .get(CLASS..CLASS + CLASS_LEN)
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| malformed("its root entry is cut short"))?;
        file.read_tree()?;
        file.read_mini()?;
        Ok(file)
    }

    /// A whole sector.
    fn sector_at(&self, number: usize) -> Result<&[u8], OpcError> {
        number
            .checked_add(1)
            .and_then(|n| n.checked_mul(self.sector))
            .and_then(|start| self.bytes.get(start..start.checked_add(self.sector)?))
            .ok_or_else(|| malformed("a sector lies outside the file"))
    }

    /// The FAT, whose sectors the header and the DIFAT chain name (sections
    /// 2.3 and 2.5).
    fn read_fat(&self) -> Result<Vec<u32>, OpcError> {
        let count = u32_at(&self.bytes, FAT_SECTORS)? as usize;
        if count > self.sectors {
            return Err(malformed("it names more FAT sectors than it holds"));
        }
        let mut locations = Vec::with_capacity(count);
        for i in 0..HEADER_DIFAT.min(count) {
            locations.push(u32_at(&self.bytes, DIFAT + i * 4)?);
        }
        let mut next = u32_at(&self.bytes, FIRST_DIFAT)?;
        let mut followed = 0;
        while locations.len() < count {
            followed += 1;
            if next > MAX_SECTOR || followed > self.sectors {
                return Err(malformed("its DIFAT chain ends early or loops"));
            }
            let held = self.sector_at(next as usize)?;
            // The last four bytes name the next DIFAT sector.
            let (entries, link) = held.split_at(self.sector - 4);
            let wanted = count - locations.len();
            locations.extend(words(entries).take(wanted));
            next = u32_at(link, 0)?;
        }
        let mut fat = Vec::with_capacity(count * (self.sector / 4));
        for location in locations {
            if location > MAX_SECTOR {
                return Err(malformed("a FAT sector has no place"));
            }
            fat.extend(words(self.sector_at(location as usize)?));
        }
        Ok(fat)
    }

    fn read_directory(&self, version: u16, limits: &Limits) -> Result<Vec<Entry>, OpcError> {
        let first = u32_at(&self.bytes, FIRST_DIRECTORY)?;
        let held = chain(&self.fat, first)?;
        let per_sector = self.sector / ENTRY_LEN;
        if held.len().saturating_mul(per_sector) > limits.max_entries as usize + per_sector {
            return Err(OpcError::TooLarge {
                what: "entries in the compound file",
            });
        }
        let mut entries = Vec::with_capacity(held.len() * per_sector);
        for number in held {
            for raw in self.sector_at(number)?.as_chunks::<ENTRY_LEN>().0 {
                let kind = raw[OBJECT_TYPE];
                let name = if kind == STORAGE || kind == STREAM || kind == ROOT {
                    let len = usize::from(u16_at(raw, NAME_LENGTH)?);
                    if !(2..=2 * (MAX_NAME + 1)).contains(&len) || len % 2 != 0 {
                        return Err(malformed("a directory entry's name length is wrong"));
                    }
                    let units: Vec<u16> = raw[..len - 2]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|p| u16::from_le_bytes(*p))
                        .collect();
                    String::from_utf16(&units)
                        .map_err(|_| malformed("a directory entry's name is not UTF-16"))?
                } else {
                    String::new()
                };
                let mut size = u64::from(u32_at(raw, SIZE)?);
                // Version 3 files may hold anything in the upper half
                // (section 2.6.3).
                if version != 3 {
                    size |= u64::from(u32_at(raw, SIZE + 4)?) << 32;
                }
                entries.push(Entry {
                    name,
                    kind,
                    start: u32_at(raw, START)?,
                    size,
                    left: u32_at(raw, LEFT)?,
                    right: u32_at(raw, RIGHT)?,
                    child: u32_at(raw, CHILD)?,
                    meta: raw
                        .get(CLASS..CLASS + STORAGE_META_LEN)
                        .and_then(|bytes| bytes.try_into().ok())
                        .ok_or_else(|| malformed("a directory entry is cut short"))?,
                    children: Vec::new(),
                });
            }
        }
        if entries.first().map(|e| e.kind) != Some(ROOT) {
            return Err(malformed("its first directory entry is not the root"));
        }
        Ok(entries)
    }

    /// Fills each storage's children by walking its sibling tree (section
    /// 2.6.4). An entry reached twice is a loop or a fork.
    fn read_tree(&mut self) -> Result<(), OpcError> {
        let mut reached = vec![false; self.entries.len()];
        reached[0] = true;
        let mut storages = vec![0usize];
        while let Some(storage) = storages.pop() {
            let mut children = Vec::new();
            let mut open = vec![self.entries[storage].child];
            while let Some(id) = open.pop() {
                if id == NO_STREAM {
                    continue;
                }
                let id = usize::try_from(id)
                    .ok()
                    .filter(|&i| i < self.entries.len())
                    .ok_or_else(|| malformed("the directory names an entry it lacks"))?;
                if std::mem::replace(&mut reached[id], true) {
                    return Err(malformed("the directory tree loops"));
                }
                match self.entries[id].kind {
                    STORAGE => storages.push(id),
                    STREAM => {}
                    _ => return Err(malformed("the directory names an unused entry")),
                }
                children.push(id);
                open.push(self.entries[id].left);
                open.push(self.entries[id].right);
            }
            children.sort_by(|&a, &b| sibling_order(&self.entries[a].name, &self.entries[b].name));
            if children.windows(2).any(|w| {
                sibling_order(&self.entries[w[0]].name, &self.entries[w[1]].name) == Ordering::Equal
            }) {
                return Err(malformed("two entries of one storage have one name"));
            }
            self.entries[storage].children = children;
        }
        Ok(())
    }

    /// The mini FAT and the mini stream (sections 2.4 and 2.6.2).
    fn read_mini(&mut self) -> Result<(), OpcError> {
        let first = u32_at(&self.bytes, FIRST_MINIFAT)?;
        if first != END_OF_CHAIN && first != FREE {
            let mut mini_fat = Vec::new();
            for number in chain(&self.fat, first)? {
                mini_fat.extend(words(self.sector_at(number)?));
            }
            self.mini_fat = mini_fat;
        }
        let root = &self.entries[0];
        if root.size > 0 {
            self.mini_stream = self.long_stream(root.start, root.size)?;
        }
        Ok(())
    }

    /// `size` bytes of the chain of sectors from `start`.
    fn long_stream(&self, start: u32, size: u64) -> Result<Vec<u8>, OpcError> {
        let size = usize::try_from(size)
            .ok()
            .filter(|&s| s <= self.bytes.len())
            .ok_or_else(|| malformed("a stream is larger than the file"))?;
        let mut out = Vec::with_capacity(size);
        for number in chain(&self.fat, start)? {
            if out.len() >= size {
                break;
            }
            // The last sector of the file may be cut short.
            let start = (number + 1).saturating_mul(self.sector);
            let want = self.sector.min(size - out.len());
            let held = self
                .bytes
                .get(start..start.saturating_add(want))
                .ok_or_else(|| malformed("a stream's sector lies outside the file"))?;
            out.extend_from_slice(held);
        }
        if out.len() < size {
            return Err(malformed("a stream is shorter than it says"));
        }
        Ok(out)
    }

    fn short_stream(&self, start: u32, size: usize) -> Result<Vec<u8>, OpcError> {
        let mut out = Vec::with_capacity(size);
        for number in chain(&self.mini_fat, start)? {
            if out.len() >= size {
                break;
            }
            let from = number * MINI_SECTOR;
            let want = MINI_SECTOR.min(size - out.len());
            let held = self
                .mini_stream
                .get(from..from + want)
                .ok_or_else(|| malformed("a short stream lies outside the mini stream"))?;
            out.extend_from_slice(held);
        }
        if out.len() < size {
            return Err(malformed("a short stream is shorter than it says"));
        }
        Ok(out)
    }

    fn find(&self, path: &[&str]) -> Option<&Entry> {
        let mut at = &self.entries[0];
        for name in path {
            let found = at
                .children
                .binary_search_by(|&c| sibling_order(&self.entries[c].name, name))
                .ok()?;
            at = &self.entries[at.children[found]];
        }
        Some(at)
    }

    /// 3 or 4 (MS-CFB section 2.2).
    pub fn version(&self) -> u16 {
        self.version
    }

    /// The class of the object the root storage holds.
    pub fn root_class(&self) -> [u8; CLASS_LEN] {
        self.root_class
    }

    /// Every storage and stream below the root, with the streams' bytes.
    pub fn items(&self) -> Result<Vec<Item>, OpcError> {
        self.items_of(0, &mut Vec::new(), &mut 0)
    }

    /// `held` counts the stream bytes copied out so far.
    fn items_of(
        &self,
        storage: usize,
        path: &mut Vec<String>,
        held: &mut usize,
    ) -> Result<Vec<Item>, OpcError> {
        if path.len() > DEEPEST_STORAGE {
            return Err(malformed("its storages nest too deeply"));
        }
        let mut out = Vec::new();
        for &child in &self.entries[storage].children {
            let entry = &self.entries[child];
            path.push(entry.name.clone());
            let name = entry.name.clone();
            if entry.kind == STORAGE {
                let items = self.items_of(child, path, held)?;
                out.push(Item::Storage {
                    name,
                    items,
                    meta: entry.meta,
                });
            } else {
                let names: Vec<&str> = path.iter().map(String::as_str).collect();
                let data = self
                    .stream(&names)?
                    .ok_or_else(|| malformed("a stream cannot be read"))?;
                // Entries may name the same sectors, each claiming up to the
                // file's length: together they cannot hold more than it.
                *held = held.saturating_add(data.len());
                if *held > self.bytes.len() {
                    return Err(malformed("its streams hold more than the file"));
                }
                out.push(Item::Stream { name, data });
            }
            path.pop();
        }
        Ok(out)
    }

    /// Whether `path` names a storage.
    pub fn is_storage(&self, path: &[&str]) -> bool {
        self.find(path).is_some_and(|e| e.kind == STORAGE)
    }

    /// Whether `path` names a stream. Nothing of it is read.
    pub fn is_stream(&self, path: &[&str]) -> bool {
        self.find(path).is_some_and(|e| e.kind == STREAM)
    }

    /// The bytes of the stream at `path`, `None` where there is no stream of
    /// that name. Names are compared without regard to case.
    pub fn stream(&self, path: &[&str]) -> Result<Option<Vec<u8>>, OpcError> {
        let Some(entry) = self.find(path).filter(|e| e.kind == STREAM) else {
            return Ok(None);
        };
        if entry.size == 0 {
            Ok(Some(Vec::new()))
        } else if entry.size < CUTOFF {
            // Below the cutoff, so it fits in a usize.
            self.short_stream(entry.start, entry.size as usize)
                .map(Some)
        } else {
            self.long_stream(entry.start, entry.size).map(Some)
        }
    }
}
