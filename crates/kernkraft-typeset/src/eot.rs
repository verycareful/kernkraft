// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Fonts embedded in a document as Embedded OpenType files (W3C Member
//! Submission 'Embedded OpenType (EOT) File Format', 5 March 2008), plain,
//! compressed with MicroType Express (W3C Member Submission 'MicroType
//! Express (MTX) Font Format', 5 March 2008) or XORed (EOT 4.4).
//!
//! The embedding permissions (EOT 4.1) are the font's own, in its `OS/2`
//! table, and are checked when the font is used.

mod ctf;
mod lzcomp;

use crate::TypesetError;

/// EOT 3: the versions of the `EMBEDDEDFONT` structure.
const VERSION_1_0: u32 = 0x0001_0000;
const VERSION_2_1: u32 = 0x0002_0001;
const VERSION_2_2: u32 = 0x0002_0002;
/// EOT 3.1: `MagicNumber`.
const MAGIC: u16 = 0x504C;
const MAGIC_AT: usize = 34;
/// Where `FamilyNameSize` starts, after the fixed fields and `Padding1`.
const NAMES_AT: usize = 82;
/// EOT 4.2: the processing flags read when loading.
const COMPRESSED: u32 = 0x0000_0004;
const XORED: u32 = 0x1000_0000;
/// EOT 4.4: the key of the XOR.
const XOR_KEY: u8 = 0x50;
/// EOT 4.3.2: the key of the `RootString` checksum.
const CHECKSUM_KEY: u32 = 0x5047_5342;
/// MTX 2.1: the header's size and the version numbers read. Version 1 has no
/// run-length flag in its blocks (MTX Appendix C).
const MTX_HEADER: usize = 10;
const MTX_VERSIONS: [u8; 2] = [1, 3];

/// The largest font that is unpacked, in bytes. A CJK font, the largest kind
/// met in documents, is a few tens of megabytes; this protects memory from a
/// file that claims more.
const MAX_FONT: usize = 64 * 1024 * 1024;

fn broken(why: &'static str) -> TypesetError {
    TypesetError::EmbeddedFont(why)
}

/// Reads of little-endian fields that fail at the end of the data.
struct Fields<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Fields<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], TypesetError> {
        let end = self.at.checked_add(n).filter(|&end| end <= self.data.len());
        let end = end.ok_or(broken("it ends too soon"))?;
        let bytes = &self.data[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    fn u16(&mut self) -> Result<u16, TypesetError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, TypesetError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A field preceded by its size in two bytes.
    fn sized(&mut self) -> Result<&'a [u8], TypesetError> {
        let size = self.u16()?;
        self.take(usize::from(size))
    }
}

/// The font program of an EOT file: a TrueType or OpenType font.
pub fn decode(data: &[u8]) -> Result<Vec<u8>, TypesetError> {
    let mut fields = Fields { data, at: 0 };
    let total = fields.u32()? as usize;
    let length = fields.u32()? as usize;
    let version = fields.u32()?;
    let flags = fields.u32()?;
    if ![VERSION_1_0, VERSION_2_1, VERSION_2_2].contains(&version) {
        return Err(broken("its version is not one EOT defines"));
    }
    if total > data.len() {
        return Err(broken("it ends too soon"));
    }
    fields.data = &data[..total];
    fields.at = MAGIC_AT;
    if fields.u16()? != MAGIC {
        return Err(broken("its magic number is wrong"));
    }
    fields.at = NAMES_AT;
    // Family, style, version and full name, each after the first preceded by
    // two bytes of padding.
    for name in 0..4 {
        if name > 0 {
            fields.take(2)?;
        }
        fields.sized()?;
    }
    if version != VERSION_1_0 {
        fields.take(2)?;
        let root = fields.sized()?;
        if version == VERSION_2_2 {
            let checksum = fields.u32()?;
            let sum: u32 = root.iter().map(|&b| u32::from(b)).sum();
            if checksum != sum ^ CHECKSUM_KEY {
                return Err(broken("its RootString checksum does not match"));
            }
            // EUDCCodePage, Padding6, Signature, EUDCFlags, EUDCFontData.
            fields.take(6)?;
            fields.sized()?;
            fields.take(4)?;
            let eudc = fields.u32()? as usize;
            fields.take(eudc)?;
        }
        if !root.is_empty() {
            return Err(broken(
                "it may only be used on the web addresses it names (RootString)",
            ));
        }
    }
    if length > MAX_FONT {
        return Err(broken("it is larger than any font this reads"));
    }
    let mut font = fields.take(length)?.to_vec();
    if flags & XORED != 0 {
        font.iter_mut().for_each(|b| *b ^= XOR_KEY);
    }
    if flags & COMPRESSED != 0 {
        font = decompress(&font)?;
    }
    Ok(font)
}

/// The font a MicroType Express file holds (MTX 2): three LZCOMP blocks of a
/// Compact Table Format font.
fn decompress(data: &[u8]) -> Result<Vec<u8>, TypesetError> {
    if data.len() < MTX_HEADER {
        return Err(broken("its compressed data has no header"));
    }
    let version = data[0];
    if !MTX_VERSIONS.contains(&version) {
        return Err(broken("its compression version is not known"));
    }
    let u24 = |at: usize| {
        usize::from(data[at]) << 16 | usize::from(data[at + 1]) << 8 | usize::from(data[at + 2])
    };
    let (second, third) = (u24(4), u24(7));
    if !(MTX_HEADER <= second && second <= third && third <= data.len()) {
        return Err(broken("its compressed blocks overlap or run past the end"));
    }
    let block = |from: usize, to: usize| lzcomp::unpack(&data[from..to], version, MAX_FONT);
    let tables = block(MTX_HEADER, second)?;
    let pushes = block(second, third)?;
    let code = block(third, data.len())?;
    ctf::rebuild(&tables, &pushes, &code, MAX_FONT)
}
