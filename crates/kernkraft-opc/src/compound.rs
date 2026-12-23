// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Telling compound files apart (MS-CFB). An Office document encrypted with a
//! password is one that holds an `EncryptedPackage` stream (MS-OFFCRYPTO
//! section 2.3.4.4); any other is taken for the old binary format.

use crate::OpcError;

const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const HEADER_LEN: usize = 512;
/// Where the header's fields lie (MS-CFB section 2.2).
const SECTOR_SHIFT: usize = 30;
const FIRST_DIRECTORY: usize = 48;
const FIRST_DIFAT: usize = 68;
const DIFAT: usize = 76;
/// FAT sector numbers the header itself holds.
const HEADER_DIFAT: usize = 109;
/// A directory entry: its length, and where its name's length lies (MS-CFB
/// section 2.6.1).
const ENTRY_LEN: usize = 128;
const NAME_LENGTH: usize = 64;
/// The largest number that names a sector; the ones above are markers (MS-CFB
/// section 2.1).
const LAST_SECTOR: u32 = 0xFFFF_FFFA;

pub(crate) fn is_compound(bytes: &[u8]) -> bool {
    bytes.starts_with(&SIGNATURE)
}

/// Why a compound file cannot be opened as a package.
pub(crate) fn refusal(bytes: &[u8]) -> OpcError {
    if holds(bytes, "EncryptedPackage") == Some(true) {
        OpcError::Encrypted
    } else {
        OpcError::OldOfficeFormat
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Whether the directory names `wanted`; `None` when the file is too broken
/// to tell.
fn holds(bytes: &[u8], wanted: &str) -> Option<bool> {
    bytes.get(..HEADER_LEN)?;
    // Version 3 has 512-byte sectors and version 4 has 4096-byte ones.
    let size: usize = match u16_at(bytes, SECTOR_SHIFT)? {
        9 => 512,
        12 => 4096,
        _ => return None,
    };
    // The header fills the first sector.
    let sector = |number: u32| {
        let start = (usize::try_from(number).ok()?.checked_add(1)?).checked_mul(size)?;
        (number <= LAST_SECTOR).then_some(())?;
        bytes.get(start..start.checked_add(size)?)
    };
    let per_sector = size / 4;
    let next = |number: u32| {
        let number = usize::try_from(number).ok()?;
        let mut index = number / per_sector;
        let fat = if index < HEADER_DIFAT {
            u32_at(bytes, DIFAT + index * 4)?
        } else {
            index -= HEADER_DIFAT;
            // Each DIFAT sector ends with the number of the next one.
            let held = per_sector - 1;
            let mut difat = sector(u32_at(bytes, FIRST_DIFAT)?)?;
            while index >= held {
                difat = sector(u32_at(difat, held * 4)?)?;
                index -= held;
            }
            u32_at(difat, index * 4)?
        };
        u32_at(sector(fat)?, number % per_sector * 4)
    };
    let name: Vec<u8> = wanted.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut at = u32_at(bytes, FIRST_DIRECTORY)?;
    // A chain cannot be longer than the file, unless it loops.
    for _ in 0..bytes.len() / size {
        if at > LAST_SECTOR {
            break;
        }
        for entry in sector(at)?.as_chunks::<ENTRY_LEN>().0 {
            // The stored length counts the closing null.
            if usize::from(u16_at(entry, NAME_LENGTH)?) == name.len() + 2
                && entry.starts_with(&name)
            {
                return Some(true);
            }
        }
        at = next(at)?;
    }
    Some(false)
}
