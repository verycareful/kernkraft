// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The entries of the ZIP archive a package is (PKWARE APPNOTE). The `zip`
//! crate reads the directory; an entry's data is unpacked here, on demand,
//! from the bytes already held.

use std::borrow::Cow;
use std::io::{Cursor, Read};
use std::ops::Range;

use ::zip::{CompressionMethod, ZipArchive};
use flate2::{read::DeflateDecoder, Crc};

use crate::limits::RATIO_CHECKED_ABOVE;
use crate::{Limits, OpcError};

#[derive(Debug)]
pub(crate) struct Entry {
    pub(crate) name: String,
    deflated: bool,
    /// The packed bytes, within the file.
    data: Range<usize>,
    size: u64,
    crc: u32,
}

/// The name an error of the archive as a whole carries.
const ARCHIVE: &str = "the ZIP archive";

fn malformed(part: &str, why: impl ToString) -> OpcError {
    OpcError::Malformed {
        part: part.to_owned(),
        why: why.to_string(),
    }
}

pub(crate) fn duplicate(name: &str) -> OpcError {
    malformed(name, "two entries have this name")
}

/// The directory of the archive in `bytes`, within the limits.
pub(crate) fn entries(bytes: &[u8], limits: &Limits) -> Result<Vec<Entry>, OpcError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| OpcError::NotAPackage)?;
    if archive.len() as u64 > u64::from(limits.max_entries) {
        return Err(OpcError::TooLarge {
            what: "number of entries",
        });
    }
    if archive.has_duplicate_names() {
        return Err(malformed(ARCHIVE, "two entries have the same name"));
    }
    let mut entries = Vec::with_capacity(archive.len());
    let (mut size, mut packed) = (0u64, 0u64);
    for at in 0..archive.len() {
        let file = archive
            .by_index_raw(at)
            .map_err(|e| malformed(ARCHIVE, e))?;
        let name = file.name().map_err(|e| malformed(ARCHIVE, e))?.into_owned();
        if file.encrypted() {
            return Err(OpcError::Encrypted);
        }
        let deflated = match file.compression() {
            CompressionMethod::Stored => false,
            CompressionMethod::Deflated => true,
            other => return Err(malformed(&name, format!("compression method {other}"))),
        };
        if file.size() > limits.max_part {
            return Err(OpcError::TooLarge { what: "part size" });
        }
        size = size.saturating_add(file.size());
        if size > limits.max_total {
            return Err(OpcError::TooLarge {
                what: "unpacked size",
            });
        }
        packed = packed.saturating_add(file.compressed_size());
        let data = file
            .data_start()
            .and_then(|start| {
                let end = start.checked_add(file.compressed_size())?;
                Some(usize::try_from(start).ok()?..usize::try_from(end).ok()?)
            })
            .filter(|data| data.end <= bytes.len())
            .ok_or_else(|| malformed(&name, "its data lies outside the file"))?;
        entries.push(Entry {
            name,
            deflated,
            data,
            size: file.size(),
            crc: file.crc32(),
        });
    }
    if size > RATIO_CHECKED_ABOVE && size > packed.saturating_mul(u64::from(limits.max_ratio)) {
        return Err(OpcError::TooLarge {
            what: "compression ratio",
        });
    }
    // Entries that share bytes unpack the same data again and again.
    if archive
        .has_overlapping_entries()
        .map_err(|e| malformed(ARCHIVE, e))?
    {
        return Err(malformed(ARCHIVE, "two entries overlap"));
    }
    Ok(entries)
}

/// The data of one entry. Never more than the size the directory declares is
/// held, and both that size and the CRC must match.
pub(crate) fn unpack<'a>(bytes: &'a [u8], entry: &Entry) -> Result<Cow<'a, [u8]>, OpcError> {
    let packed = &bytes[entry.data.clone()];
    let data = if entry.deflated {
        let mut data = Vec::new();
        // One byte past the declared size is enough to see it is wrong.
        DeflateDecoder::new(packed)
            .take(entry.size.saturating_add(1))
            .read_to_end(&mut data)
            .map_err(|e| malformed(&entry.name, e))?;
        Cow::Owned(data)
    } else {
        Cow::Borrowed(packed)
    };
    if data.len() as u64 != entry.size {
        return Err(malformed(&entry.name, "its size is not the one declared"));
    }
    let mut crc = Crc::new();
    crc.update(&data);
    if crc.sum() != entry.crc {
        return Err(malformed(&entry.name, "its CRC does not match"));
    }
    Ok(data)
}
