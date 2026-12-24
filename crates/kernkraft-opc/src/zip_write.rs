// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Writing a package's ZIP archive (ECMA-376 Part 2 Annex B; the records are
//! PKWARE's APPNOTE's). An entry that is kept is copied from the archive it
//! was read from, header and packed data; only where it lies is written anew.

use std::io::Write;

use flate2::{write::DeflateEncoder, Compression, Crc};

use crate::zip::{Entry, CENTRAL_LEN};
use crate::OpcError;

const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const END_SIGNATURE: u32 = 0x0605_4b50;
const END64_SIGNATURE: u32 = 0x0606_4b50;
const LOCATOR64_SIGNATURE: u32 = 0x0706_4b50;
/// The extra field holding the values too large for their places.
const ZIP64_FIELD: u16 = 1;
/// The versions needed to read DEFLATE and ZIP64 (Annex B, Table B.3).
const VERSION_DEFLATE: u16 = 20;
const VERSION_ZIP64: u16 = 45;
/// The compression methods a package may use (Annex B, Table B.4).
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
/// The general purpose bit that says a name is UTF-8 (APPNOTE).
const UTF8_NAME: u16 = 1 << 11;
/// 1 January 1980 at midnight, the earliest MS-DOS time: what Office writes,
/// and no clock is needed.
const TIME: u16 = 0;
const DATE: u16 = 0x21;
/// The values that say "look in the ZIP64 records".
const MARK16: u16 = u16::MAX;
const MARK32: u32 = u32::MAX;

/// Where the fields of a central directory record lie.
const VERSION_MADE_BY: usize = 4;
const VERSION_NEEDED: usize = 6;
const FLAGS: usize = 8;
const PACKED_SIZE: usize = 20;
const SIZE: usize = 24;
const NAME_LENGTH: usize = 28;
const EXTRA_LENGTH: usize = 30;
const COMMENT_LENGTH: usize = 32;
const INTERNAL: usize = 36;
const EXTERNAL: usize = 38;
const OFFSET: usize = 42;

fn broken() -> OpcError {
    OpcError::Malformed {
        part: "the ZIP archive".to_owned(),
        why: "a directory record does not hold what it says".to_owned(),
    }
}

/// A value for a 32-bit place, or the mark that it is held elsewhere.
fn narrow(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(MARK32)
}

fn put(out: &mut Vec<u8>, values: &[u16]) {
    for value in values {
        out.extend(value.to_le_bytes());
    }
}

fn read16(record: &[u8], at: usize) -> Result<u16, OpcError> {
    let held = record.get(at..).and_then(|r| r.first_chunk::<2>());
    held.map(|b| u16::from_le_bytes(*b)).ok_or_else(broken)
}

fn read32(record: &[u8], at: usize) -> Result<u32, OpcError> {
    let held = record.get(at..).and_then(|r| r.first_chunk::<4>());
    held.map(|b| u32::from_le_bytes(*b)).ok_or_else(broken)
}

/// The ZIP64 extra field with these values, or nothing for none.
fn zip64_field(values: &[u64]) -> Vec<u8> {
    let mut field = Vec::new();
    if !values.is_empty() {
        put(&mut field, &[ZIP64_FIELD, (values.len() * 8) as u16]);
        for value in values {
            field.extend(value.to_le_bytes());
        }
    }
    field
}

/// The central record of a kept entry, saying it now lies at `offset`.
fn relocated(record: &[u8], offset: u64) -> Result<Vec<u8>, OpcError> {
    let mut out = record.to_vec();
    let marked = read32(record, OFFSET)? == MARK32;
    if !marked && offset < u64::from(MARK32) {
        out.get_mut(OFFSET..OFFSET + 4)
            .ok_or_else(broken)?
            .copy_from_slice(&narrow(offset).to_le_bytes());
        return Ok(out);
    }
    // The offset goes into the ZIP64 field, after the sizes it holds.
    let before = usize::from(read32(record, SIZE)? == MARK32) * 8
        + usize::from(read32(record, PACKED_SIZE)? == MARK32) * 8;
    let extra_from = CENTRAL_LEN + usize::from(read16(record, NAME_LENGTH)?);
    let extra_length = usize::from(read16(record, EXTRA_LENGTH)?);
    let extra = record
        .get(extra_from..extra_from + extra_length)
        .ok_or_else(broken)?;
    let mut at = 0;
    let mut field = None;
    while at + 4 <= extra.len() {
        let length = usize::from(read16(extra, at + 2)?);
        if read16(extra, at)? == ZIP64_FIELD {
            field = Some(at..at + 4 + length);
            break;
        }
        at += 4 + length;
    }
    let field = field.unwrap_or(extra.len()..extra.len());
    let old = extra.get(field.clone()).ok_or_else(broken)?;
    let mut values = old.get(4..).unwrap_or_default().to_vec();
    if values.len() < before + if marked { 8 } else { 0 } {
        return Err(broken());
    }
    let replaced = if marked {
        before..before + 8
    } else {
        before..before
    };
    values.splice(replaced, offset.to_le_bytes());
    let mut new = Vec::new();
    new.extend_from_slice(&extra[..field.start]);
    let length = u16::try_from(values.len()).map_err(|_| broken())?;
    put(&mut new, &[ZIP64_FIELD, length]);
    new.extend(values);
    new.extend_from_slice(&extra[field.end..]);
    let length = u16::try_from(new.len()).map_err(|_| broken())?;
    out.splice(extra_from..extra_from + extra_length, new);
    out[EXTRA_LENGTH..EXTRA_LENGTH + 2].copy_from_slice(&length.to_le_bytes());
    out[OFFSET..OFFSET + 4].copy_from_slice(&MARK32.to_le_bytes());
    let needed = read16(record, VERSION_NEEDED)?.max(VERSION_ZIP64);
    out[VERSION_NEEDED..VERSION_NEEDED + 2].copy_from_slice(&needed.to_le_bytes());
    Ok(out)
}

/// The archive being written.
#[derive(Default)]
pub(crate) struct Writer {
    out: Vec<u8>,
    directory: Vec<u8>,
    count: u64,
}

impl Writer {
    /// Copies an entry of `source` as it is.
    pub(crate) fn copy(&mut self, source: &[u8], entry: &Entry) -> Result<(), OpcError> {
        let offset = self.out.len() as u64;
        let local = source.get(entry.local.clone()).ok_or_else(broken)?;
        let central = source.get(entry.central.clone()).ok_or_else(broken)?;
        self.directory.extend(relocated(central, offset)?);
        self.out.extend_from_slice(local);
        self.count += 1;
        Ok(())
    }

    /// Writes new data under `name`. `replaced` is the central record of the
    /// entry it replaces, whose name, as it is written, attributes and comment
    /// are kept.
    pub(crate) fn write(
        &mut self,
        name: &[u8],
        data: &[u8],
        replaced: Option<&[u8]>,
    ) -> Result<(), OpcError> {
        self.add(name, data, replaced, false)
    }

    /// As [`Writer::write`], but stored as it is, never compressed.
    pub(crate) fn store(
        &mut self,
        name: &[u8],
        data: &[u8],
        replaced: Option<&[u8]>,
    ) -> Result<(), OpcError> {
        self.add(name, data, replaced, true)
    }

    fn add(
        &mut self,
        name: &[u8],
        data: &[u8],
        replaced: Option<&[u8]>,
        stored: bool,
    ) -> Result<(), OpcError> {
        let failed = |source| OpcError::Io {
            path: String::from_utf8_lossy(name).into_owned().into(),
            source,
        };
        let deflated = if stored {
            Vec::new()
        } else {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(data).map_err(failed)?;
            encoder.finish().map_err(failed)?
        };
        // Pictures and media are packed already, and only grow.
        let (method, packed) = if !stored && deflated.len() < data.len() {
            (DEFLATED, deflated.as_slice())
        } else {
            (STORED, data)
        };
        let mut crc = Crc::new();
        crc.update(data);
        let (size, length) = (data.len() as u64, packed.len() as u64);
        let offset = self.out.len() as u64;
        let large = |v: u64| v >= u64::from(MARK32);
        let (name, flags) = match replaced {
            Some(record) => {
                let length = usize::from(read16(record, NAME_LENGTH)?);
                let held = record.get(CENTRAL_LEN..CENTRAL_LEN + length);
                (held.ok_or_else(broken)?, read16(record, FLAGS)? & UTF8_NAME)
            }
            // A name that is not ASCII is UTF-8, and says so (APPNOTE).
            None => (name, if name.is_ascii() { 0 } else { UTF8_NAME }),
        };
        let name_length = u16::try_from(name.len()).map_err(|_| broken())?;

        // A local header holds both sizes or neither in its ZIP64 field.
        let both = large(size) || large(length);
        let sizes: &[u64] = if both { &[size, length] } else { &[] };
        let local_extra = zip64_field(sizes);
        let needed = if both { VERSION_ZIP64 } else { VERSION_DEFLATE };
        self.out.extend(LOCAL_SIGNATURE.to_le_bytes());
        put(&mut self.out, &[needed, flags, method, TIME, DATE]);
        self.out.extend(crc.sum().to_le_bytes());
        for value in [length, size] {
            let value = if both { MARK32 } else { narrow(value) };
            self.out.extend(value.to_le_bytes());
        }
        put(&mut self.out, &[name_length, local_extra.len() as u16]);
        self.out.extend_from_slice(name);
        self.out.extend(local_extra);
        self.out.extend_from_slice(packed);

        let held: Vec<u64> = [size, length, offset]
            .into_iter()
            .filter(|v| large(*v))
            .collect();
        let extra = zip64_field(&held);
        let needed = if held.is_empty() {
            VERSION_DEFLATE
        } else {
            VERSION_ZIP64
        };
        let (mut made_by, mut internal, mut external) = (VERSION_DEFLATE, 0, 0);
        let mut comment: &[u8] = &[];
        if let Some(record) = replaced {
            made_by = read16(record, VERSION_MADE_BY)?;
            internal = read16(record, INTERNAL)?;
            external = read32(record, EXTERNAL)?;
            let length = usize::from(read16(record, COMMENT_LENGTH)?);
            let from = record.len().checked_sub(length).ok_or_else(broken)?;
            comment = &record[from..];
        }
        let central = &mut self.directory;
        central.extend(CENTRAL_SIGNATURE.to_le_bytes());
        put(central, &[made_by, needed, flags, method, TIME, DATE]);
        central.extend(crc.sum().to_le_bytes());
        central.extend(narrow(length).to_le_bytes());
        central.extend(narrow(size).to_le_bytes());
        let lengths = [name_length, extra.len() as u16, comment.len() as u16];
        put(central, &lengths);
        // The disk the entry starts on.
        put(central, &[0, internal]);
        central.extend(external.to_le_bytes());
        central.extend(narrow(offset).to_le_bytes());
        central.extend_from_slice(name);
        central.extend(extra);
        central.extend_from_slice(comment);
        self.count += 1;
        Ok(())
    }

    /// Ends the archive: the central directory and the end records, the ZIP64
    /// ones only where a value does not fit without them.
    pub(crate) fn finish(mut self, comment: &[u8]) -> Result<Vec<u8>, OpcError> {
        let start = self.out.len() as u64;
        let length = self.directory.len() as u64;
        self.out.append(&mut self.directory);
        let count16 = u16::try_from(self.count).unwrap_or(MARK16);
        if count16 == MARK16 || length >= u64::from(MARK32) || start >= u64::from(MARK32) {
            let end = self.out.len() as u64;
            self.out.extend(END64_SIGNATURE.to_le_bytes());
            // The record's own length, after this field.
            self.out.extend(44u64.to_le_bytes());
            put(&mut self.out, &[VERSION_ZIP64, VERSION_ZIP64]);
            // This disk and the one the directory starts on.
            self.out.extend([0; 8]);
            for value in [self.count, self.count, length, start] {
                self.out.extend(value.to_le_bytes());
            }
            self.out.extend(LOCATOR64_SIGNATURE.to_le_bytes());
            self.out.extend(0u32.to_le_bytes());
            self.out.extend(end.to_le_bytes());
            // The number of disks.
            self.out.extend(1u32.to_le_bytes());
        }
        self.out.extend(END_SIGNATURE.to_le_bytes());
        put(&mut self.out, &[0, 0, count16, count16]);
        self.out.extend(narrow(length).to_le_bytes());
        self.out.extend(narrow(start).to_le_bytes());
        let comment_length = u16::try_from(comment.len()).map_err(|_| broken())?;
        put(&mut self.out, &[comment_length]);
        self.out.extend_from_slice(comment);
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A central record for an entry named `a` of 3 bytes, at `offset`, with
    /// `extra`.
    fn record(sizes: u32, offset: u32, extra: &[u8]) -> Vec<u8> {
        let mut r = CENTRAL_SIGNATURE.to_le_bytes().to_vec();
        put(&mut r, &[20, 20, 0, 0, 0, DATE]);
        r.extend(0u32.to_le_bytes());
        r.extend(sizes.to_le_bytes());
        r.extend(sizes.to_le_bytes());
        put(&mut r, &[1, extra.len() as u16, 0, 0, 0]);
        r.extend(0u32.to_le_bytes());
        r.extend(offset.to_le_bytes());
        r.push(b'a');
        r.extend(extra);
        r
    }

    /// A record moved past 4 GiB, which no test can make a file for.
    #[test]
    fn an_offset_past_32_bits_goes_into_the_zip64_field() {
        const FAR: u64 = 1 << 33;
        let other = [0x0A, 0x22, 2, 0, 9, 9];
        let moved = relocated(&record(3, 7, &other), FAR).unwrap();
        let expected = {
            let extra = [&other[..], &zip64_field(&[FAR])].concat();
            let mut r = record(3, MARK32, &extra);
            r[VERSION_NEEDED] = 45;
            r
        };
        assert_eq!(moved, expected);
        // Sizes already held there stay before it, and a held offset is
        // written over.
        let held = zip64_field(&[3, 3, 5]);
        let moved = relocated(&record(MARK32, MARK32, &held), FAR).unwrap();
        let mut expected = record(MARK32, MARK32, &zip64_field(&[3, 3, FAR]));
        expected[VERSION_NEEDED] = 45;
        assert_eq!(moved, expected);
    }
}
