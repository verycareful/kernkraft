// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The pictures of the blip store (MS-ODRAW sections 2.2.20 to 2.2.32) as
//! files a deck can hold.

use std::io::Read;

use crate::record::{kind, Record};
use crate::PptError;

/// Blip record types (MS-ODRAW sections 2.2.24 to 2.2.30), with JPEG's
/// second type.
const EMF: u16 = 0xF01A;
const WMF: u16 = 0xF01B;
const PICT: u16 = 0xF01C;
const JPEG: u16 = 0xF01D;
const PNG: u16 = 0xF01E;
const DIB: u16 = 0xF01F;
const TIFF: u16 = 0xF029;
const CMYK_JPEG: u16 = 0xF02A;

/// Where `foDelay` lies in a File BLIP Store Entry (section 2.2.32), and the
/// entry's fixed fields before a name and an embedded blip.
const OFFSET_AT: usize = 28;
const ENTRY_LEN: usize = 36;
const NAME_LENGTH_AT: usize = 33;

/// A unique identifier, and the two an odd `recInstance` has (sections
/// 2.2.24 to 2.2.30).
const UID: usize = 16;

/// The header of a metafile's bytes (section 2.2.31), and its fields.
const METAFILE_HEADER: usize = 34;
const SIZE_X: usize = 20;
const COMPRESSION: usize = 32;
const DEFLATED: u8 = 0;

/// The most a metafile may unpack to.
const MAX_METAFILE: u64 = 256 * 1024 * 1024;
/// The size of a `BITMAPCOREHEADER`.
const CORE_HEADER: u32 = 12;

#[derive(Debug, Clone)]
pub(crate) struct Picture {
    pub extension: &'static str,
    pub content_type: &'static str,
    pub data: Vec<u8>,
}

/// The picture of a blip store entry, `None` where the store holds no
/// picture a deck can show.
pub(crate) fn picture(entry: &Record, pictures: &[u8]) -> Result<Option<Picture>, PptError> {
    if entry.kind != kind::FBSE {
        // A blip kept in the store itself.
        return blip(entry);
    }
    if entry.data.len() < ENTRY_LEN {
        return Err(PptError::Malformed("a picture entry is too short"));
    }
    let name = usize::from(entry.bytes::<1>(NAME_LENGTH_AT)?[0]);
    let embedded = entry.data.get(ENTRY_LEN + name..).unwrap_or_default();
    if embedded.len() > 8 {
        return blip(&Record::at(embedded, 0)?);
    }
    let offset = entry.u32(OFFSET_AT)?;
    let Ok(offset) = usize::try_from(offset) else {
        return Ok(None);
    };
    if offset >= pictures.len() {
        return Ok(None);
    }
    blip(&Record::at(pictures, offset)?)
}

fn blip(record: &Record) -> Result<Option<Picture>, PptError> {
    // Each type's second identifier is told by an odd `recInstance`.
    let ids = if record.instance & 1 == 1 {
        2 * UID
    } else {
        UID
    };
    let after = |n: usize| {
        record
            .data
            .get(n..)
            .ok_or(PptError::Malformed("a picture is too short"))
    };
    let picture = |extension, content_type, data: Vec<u8>| {
        Ok(Some(Picture {
            extension,
            content_type,
            data,
        }))
    };
    match record.kind {
        // Bitmaps: the identifiers and a tag byte, then the file.
        JPEG | CMYK_JPEG => picture("jpeg", "image/jpeg", after(ids + 1)?.to_vec()),
        PNG => picture("png", "image/png", after(ids + 1)?.to_vec()),
        TIFF => picture("tiff", "image/tiff", after(ids + 1)?.to_vec()),
        DIB => picture("bmp", "image/bmp", bitmap_file(after(ids + 1)?)?),
        EMF => match metafile(after(ids)?)? {
            Some((_, data)) => picture("emf", "image/x-emf", data),
            None => Ok(None),
        },
        WMF => match metafile(after(ids)?)? {
            Some((header, data)) => picture("wmf", "image/x-wmf", placeable(header, data)?),
            None => Ok(None),
        },
        PICT => Ok(None),
        _ => Ok(None),
    }
}

/// A metafile's header and its bytes.
type Unpacked<'a> = (&'a [u8], Vec<u8>);

/// A metafile's header and its bytes, unpacked; `None` for one too large to
/// be held, which is not stored cut short.
fn metafile(data: &[u8]) -> Result<Option<Unpacked<'_>>, PptError> {
    let header = data
        .get(..METAFILE_HEADER)
        .ok_or(PptError::Malformed("a metafile is too short"))?;
    let body = data.get(METAFILE_HEADER..).unwrap_or_default();
    if header[COMPRESSION] != DEFLATED {
        return Ok(Some((header, body.to_vec())));
    }
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(body)
        .take(MAX_METAFILE + 1)
        .read_to_end(&mut out)
        .map_err(|_| PptError::Malformed("a metafile does not unpack"))?;
    let held = u64::try_from(out.len()).is_ok_and(|length| length <= MAX_METAFILE);
    Ok(held.then_some((header, out)))
}

/// The key of an Aldus placeable metafile header, which a WMF file in a
/// package starts with.
const PLACEABLE: u32 = 0x9AC6_CDD7;

/// English Metric Units in a master unit, 576 to an inch.
const EMU_PER_UNIT: f64 = 1587.5;
const UNITS_PER_INCH: u16 = 576;

/// A WMF with the header that gives its size, from the blip's own.
fn placeable(header: &[u8], data: Vec<u8>) -> Result<Vec<u8>, PptError> {
    if data.get(..4) == Some(&PLACEABLE.to_le_bytes()) {
        return Ok(data);
    }
    let size = |at: usize| {
        let bytes = [header[at], header[at + 1], header[at + 2], header[at + 3]];
        let units = (f64::from(i32::from_le_bytes(bytes)) / EMU_PER_UNIT).round();
        units.clamp(1.0, f64::from(i16::MAX)) as i16
    };
    let mut words = Vec::with_capacity(11);
    let [low, high] = [PLACEABLE as u16, (PLACEABLE >> 16) as u16];
    words.extend([low, high, 0, 0, 0]);
    words.extend([size(SIZE_X) as u16, size(SIZE_X + 4) as u16]);
    words.extend([UNITS_PER_INCH, 0, 0]);
    let checksum = words.iter().fold(0, |a, &b| a ^ b);
    words.push(checksum);
    let mut out: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    out.extend(data);
    Ok(out)
}

/// The length of a `BITMAPFILEHEADER`.
const FILE_HEADER: usize = 14;

/// A device-independent bitmap with the file header a `.bmp` starts with.
fn bitmap_file(dib: &[u8]) -> Result<Vec<u8>, PptError> {
    let field = |at: usize| {
        dib.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or(PptError::Malformed("a bitmap is too short"))
    };
    let header = field(0)?;
    // `BITMAPCOREHEADER` has 16 bit sizes, no count of colours, and three
    // bytes for each of them.
    let core = header == CORE_HEADER;
    let bits = if core {
        field(8)? >> 16
    } else {
        field(14)? & 0xFFFF
    };
    let compression = if core { 0 } else { field(16)? };
    let used = if core { 0 } else { field(32)? };
    let entry = if core { 3 } else { 4 };
    let colours = if used != 0 {
        used
    } else if bits <= 8 {
        1 << bits
    } else {
        0
    };
    // Bit fields with the plain header keep three masks before the pixels.
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    };
    let pixels = u64::from(header) + u64::from(colours) * entry + masks + FILE_HEADER as u64;
    let length = dib.len() + FILE_HEADER;
    let (Ok(pixels), Ok(length)) = (u32::try_from(pixels), u32::try_from(length)) else {
        return Err(PptError::Malformed("a bitmap is too large"));
    };
    let mut out = b"BM".to_vec();
    out.extend(length.to_le_bytes());
    out.extend([0; 4]);
    out.extend(pixels.to_le_bytes());
    out.extend(dib);
    Ok(out)
}
