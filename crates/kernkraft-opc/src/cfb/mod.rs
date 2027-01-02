// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Compound files (MS-CFB): storages and streams inside one file, as the old
//! binary Office formats and password-protected packages are laid out.

mod read;
mod write;

pub use read::CompoundFile;
pub use write::{replace, write};

use crate::OpcError;

/// The identification every compound file starts with (MS-CFB section 2.2).
pub const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// The header's length, and where its fields lie (MS-CFB section 2.2).
const HEADER_LEN: usize = 512;
const MINOR_VERSION: usize = 24;
const MAJOR_VERSION: usize = 26;
const BYTE_ORDER: usize = 28;
const SECTOR_SHIFT: usize = 30;
const MINI_SHIFT: usize = 32;
const DIRECTORY_SECTORS: usize = 40;
const FAT_SECTORS: usize = 44;
const FIRST_DIRECTORY: usize = 48;
const CUTOFF_FIELD: usize = 56;
const FIRST_MINIFAT: usize = 60;
const MINIFAT_SECTORS: usize = 64;
const FIRST_DIFAT: usize = 68;
const DIFAT_SECTORS: usize = 72;
const DIFAT: usize = 76;
/// FAT sector numbers the header itself holds.
const HEADER_DIFAT: usize = 109;

/// The values the header must hold (MS-CFB section 2.2).
const MINOR: u16 = 0x003E;
const LITTLE_ENDIAN: u16 = 0xFFFE;
const MINI_SHIFT_VALUE: u16 = 6;
/// The length of a mini sector, `1 << MINI_SHIFT_VALUE`.
const MINI_SECTOR: usize = 64;
/// A stream shorter than this lies in the mini stream (MS-CFB section 2.2).
const CUTOFF: u64 = 4096;
/// Version 3 has 512-byte sectors and version 4 has 4096-byte ones.
const VERSIONS: [(u16, u16); 2] = [(3, 9), (4, 12)];

/// Sector numbers that are markers (MS-CFB section 2.1): every number above
/// the largest regular one.
const MAX_SECTOR: u32 = 0xFFFF_FFFA;
const DIFAT_MARK: u32 = 0xFFFF_FFFC;
const FAT_MARK: u32 = 0xFFFF_FFFD;
const END_OF_CHAIN: u32 = 0xFFFF_FFFE;
const FREE: u32 = 0xFFFF_FFFF;
/// The directory's "no entry" (MS-CFB section 2.6.1).
const NO_STREAM: u32 = 0xFFFF_FFFF;

/// A directory entry (MS-CFB section 2.6.1): its length and fields.
const ENTRY_LEN: usize = 128;
const NAME_LENGTH: usize = 64;
const OBJECT_TYPE: usize = 66;
const COLOR: usize = 67;
const LEFT: usize = 68;
const RIGHT: usize = 72;
const CHILD: usize = 76;
/// The class of the object a storage holds, `CLASS_LEN` bytes.
const CLASS: usize = 80;
const CLASS_LEN: usize = 16;
/// The class, the state bits and the two times of a directory entry, which
/// lie together from `CLASS`.
pub const STORAGE_META_LEN: usize = 36;
/// Storages nested deeper than this are not read as a whole.
const DEEPEST_STORAGE: usize = 32;
const START: usize = 116;
const SIZE: usize = 120;
const STORAGE: u8 = 1;
const STREAM: u8 = 2;
const ROOT: u8 = 5;
const RED: u8 = 0;
const BLACK: u8 = 1;
/// UTF-16 units of a name, without its closing null.
const MAX_NAME: usize = 31;
const ROOT_NAME: &str = "Root Entry";
/// Characters a name must not hold (MS-CFB section 2.6.1).
const BARRED: [char; 4] = ['/', '\\', ':', '!'];

/// The sector at file offset 0x7FFFFF00 and on, which holds no data (MS-CFB
/// section 2.8).
const RANGE_LOCK_OFFSET: u64 = 0x7FFF_FF00;

/// One storage or stream to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Stream {
        name: String,
        data: Vec<u8>,
    },
    Storage {
        name: String,
        items: Vec<Item>,
        /// The storage's class, state bits and times as its directory entry
        /// holds them. All zero for a new storage.
        meta: [u8; STORAGE_META_LEN],
    },
}

impl Item {
    fn name(&self) -> &str {
        match self {
            Item::Stream { name, .. } | Item::Storage { name, .. } => name,
        }
    }
}

fn malformed(why: &str) -> OpcError {
    OpcError::Malformed {
        part: "compound file".to_owned(),
        why: why.to_owned(),
    }
}

/// A name's UTF-16 units in upper case, one unit to one unit: the simple case
/// conversion MS-CFB section 2.6.4 names. A surrogate, or a unit whose upper
/// case is not one unit, stays as it is.
fn folded(name: &str) -> Vec<u16> {
    name.encode_utf16()
        .map(|unit| {
            let mut upper = match char::from_u32(u32::from(unit)) {
                Some(c) => c.to_uppercase(),
                None => return unit,
            };
            match (upper.next(), upper.next()) {
                (Some(one), None) => u16::try_from(u32::from(one)).unwrap_or(unit),
                _ => unit,
            }
        })
        .collect()
}

/// The order of siblings in the directory (MS-CFB section 2.6.4): the shorter
/// name first, then by the upper-case units.
fn sibling_order(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (folded(a), folded(b));
    a.len().cmp(&b.len()).then(a.cmp(&b))
}
