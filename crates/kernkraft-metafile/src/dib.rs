// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Device independent bitmaps ([MS-WMF] 2.2.2.9) as straight RGBA rows from
//! the top.

use std::io::Cursor;

use image::{ImageFormat, ImageReader};
use kernkraft_scene::Bitmap;

use crate::bytes::Bytes;
use crate::MetafileError;

/// The `Compression` values of [MS-WMF] 2.1.1.7.
const RGB: u32 = 0;
const RLE8: u32 = 1;
const RLE4: u32 = 2;
const BIT_FIELDS: u32 = 3;
const JPEG: u32 = 4;
const PNG: u32 = 5;
/// The sizes of the two headers that decide the layout: `BitmapCoreHeader`
/// and `BitmapInfoHeader`, which the later headers extend.
const CORE: usize = 12;
const INFO: usize = 40;

/// What the fourth byte and the colours of a bitmap say of its opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Alpha {
    Opaque,
    /// Four byte pixels with colours premultiplied by their alpha.
    Premultiplied,
    /// Pixels of this colour are clear.
    Key([u8; 3]),
}

pub(crate) enum Fault {
    /// Left out and reported.
    Unsupported(&'static str),
    /// The whole picture is refused.
    Fatal(MetafileError),
}

impl From<MetafileError> for Fault {
    fn from(error: MetafileError) -> Fault {
        match error {
            MetafileError::Truncated => Fault::Unsupported("a bitmap cut short"),
            other => Fault::Fatal(other),
        }
    }
}

struct Header {
    width: u32,
    height: u32,
    bottom_up: bool,
    bits: u16,
    compression: u32,
    /// Where the palette starts, and how long each of its entries is.
    palette_at: usize,
    colours: usize,
    entry: usize,
    masks: [u32; 3],
}

impl Header {
    fn read(info: Bytes<'_>) -> Result<Header, Fault> {
        let size = info.u32(0)? as usize;
        let (width, height, bits, compression, used, entry) = if size == CORE {
            let width = i32::from(info.u16(4)?);
            let height = i32::from(info.i16(6)?);
            (width, height, info.u16(10)?, RGB, 0, 3)
        } else if size >= INFO {
            (
                info.i32(4)?,
                info.i32(8)?,
                info.u16(14)?,
                info.u32(16)?,
                info.u32(32)?,
                4,
            )
        } else {
            return Err(Fault::Unsupported("a bitmap with an unknown header"));
        };
        if width <= 0 || height == 0 {
            return Err(Fault::Unsupported("a bitmap with no size"));
        }
        let mut masks = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF];
        if bits == 16 {
            masks = [0x7C00, 0x03E0, 0x001F];
        }
        let mut palette_at = size;
        if compression == BIT_FIELDS {
            masks = [info.u32(INFO)?, info.u32(INFO + 4)?, info.u32(INFO + 8)?];
            if size == INFO {
                palette_at += 12;
            }
        }
        let colours = match bits {
            1 | 4 | 8 if used == 0 => 1usize << bits,
            1 | 4 | 8 => (used as usize).min(1 << bits),
            _ => used.min(256) as usize,
        };
        Ok(Header {
            width: width.unsigned_abs(),
            height: height.unsigned_abs(),
            bottom_up: height > 0,
            bits,
            compression,
            palette_at,
            colours,
            entry,
            masks,
        })
    }

    fn end(&self) -> usize {
        self.palette_at + self.colours * self.entry
    }
}

/// Splits a packed bitmap, header, palette and pixels together.
pub(crate) fn split(packed: &[u8]) -> Result<(&[u8], &[u8]), Fault> {
    let end = Header::read(Bytes(packed))?.end();
    if end > packed.len() {
        return Err(Fault::Unsupported("a bitmap cut short"));
    }
    Ok(packed.split_at(end))
}

/// One channel of a pixel cut out by `mask`, stretched to 0 to 255.
fn channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let value = u64::from((pixel & mask) >> mask.trailing_zeros());
    let most = u64::from(mask >> mask.trailing_zeros());
    ((value * 255 + most / 2) / most) as u8
}

/// The bitmap of `info` and `bits`, of no more than `most` pixels.
pub(crate) fn decode(info: &[u8], bits: &[u8], alpha: Alpha, most: u64) -> Result<Bitmap, Fault> {
    let header = Header::read(Bytes(info))?;
    let within = |width: u32, height: u32| {
        if u64::from(width) * u64::from(height) > most {
            Err(Fault::Fatal(MetafileError::TooLarge("bitmap pixels")))
        } else {
            Ok(())
        }
    };
    if header.compression == JPEG || header.compression == PNG {
        let format = if header.compression == JPEG {
            ImageFormat::Jpeg
        } else {
            ImageFormat::Png
        };
        return decode_stream(bits, Some(format), most);
    }
    let (width, height) = (header.width, header.height);
    within(width, height)?;
    let mut palette = Vec::with_capacity(header.colours);
    for index in 0..header.colours {
        let at = header.palette_at + index * header.entry;
        let entry = Bytes(info).slice(at, 3)?;
        palette.push([entry[2], entry[1], entry[0]]);
    }
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let row_of = |line: u32| {
        let row = if header.bottom_up {
            height - 1 - line
        } else {
            line
        };
        row as usize * width as usize * 4
    };
    match (header.compression, header.bits) {
        (RGB, 1 | 4 | 8 | 16 | 24 | 32) | (BIT_FIELDS, 16 | 32) => {
            let stride = (width as usize * usize::from(header.bits)).div_ceil(32) * 4;
            for line in 0..height {
                let row = Bytes(bits).slice(line as usize * stride, stride)?;
                let out = &mut rgba[row_of(line)..][..width as usize * 4];
                for (x, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let colour = match header.bits {
                        1 | 4 | 8 => {
                            let per = 8 / usize::from(header.bits);
                            let byte = row.get(x / per).copied().unwrap_or_default();
                            let shift = 8 - usize::from(header.bits) * (x % per + 1);
                            let index = (byte >> shift) & (0xFFu8 >> (8 - header.bits));
                            let [r, g, b] =
                                palette.get(usize::from(index)).copied().unwrap_or_default();
                            [r, g, b, 255]
                        }
                        16 => {
                            let v = u32::from(Bytes(row).u16(x * 2)?);
                            let [r, g, b] = header.masks.map(|mask| channel(v, mask));
                            [r, g, b, 255]
                        }
                        24 => {
                            let p = Bytes(row).slice(x * 3, 3)?;
                            [p[2], p[1], p[0], 255]
                        }
                        _ => {
                            let v = Bytes(row).u32(x * 4)?;
                            let [r, g, b] = header.masks.map(|mask| channel(v, mask));
                            [r, g, b, (v >> 24) as u8]
                        }
                    };
                    pixel.copy_from_slice(&colour);
                }
            }
        }
        (RLE8, 8) | (RLE4, 4) => {
            let indices = run_length(Bytes(bits), width, height, header.compression == RLE4)?;
            for line in 0..height {
                let row = &indices[line as usize * width as usize..][..width as usize];
                let out = &mut rgba[row_of(line)..][..width as usize * 4];
                for (pixel, &index) in out.as_chunks_mut::<4>().0.iter_mut().zip(row) {
                    let [r, g, b] = palette.get(usize::from(index)).copied().unwrap_or_default();
                    pixel.copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
        _ => return Err(Fault::Unsupported("a bitmap of an unknown kind")),
    }
    let mut bitmap = Bitmap {
        width,
        height,
        rgba,
    };
    apply(&mut bitmap, alpha, header.bits);
    Ok(bitmap)
}

fn apply(bitmap: &mut Bitmap, alpha: Alpha, bits: u16) {
    for p in bitmap.rgba.as_chunks_mut::<4>().0.iter_mut() {
        match alpha {
            Alpha::Premultiplied if bits == 32 => {
                let a = u32::from(p[3]);
                for c in &mut p[..3] {
                    *c = (u32::from(*c) * 255 + a / 2)
                        .checked_div(a)
                        .unwrap_or(0)
                        .min(255) as u8;
                }
            }
            Alpha::Key(key) if p[..3] == key => p[3] = 0,
            _ => p[3] = 255,
        }
    }
}

/// The colour indices of a run length coded bitmap ([MS-WMF] 3.1.6), its
/// lines in the order they are stored.
fn run_length(bits: Bytes<'_>, width: u32, height: u32, four: bool) -> Result<Vec<u8>, Fault> {
    let mut out = vec![0u8; width as usize * height as usize];
    let (mut x, mut y, mut at) = (0usize, 0usize, 0usize);
    let mut put = |x: usize, y: usize, index: u8| {
        if x < width as usize && y < height as usize {
            out[y * width as usize + x] = index;
        }
    };
    let nibble = |byte: u8, i: usize| {
        if i.is_multiple_of(2) {
            byte >> 4
        } else {
            byte & 0xF
        }
    };
    while y < height as usize && at + 1 < bits.len() {
        let (count, value) = (bits.u8(at)?, bits.u8(at + 1)?);
        at += 2;
        if count > 0 {
            for i in 0..usize::from(count) {
                put(x, y, if four { nibble(value, i) } else { value });
                x += 1;
            }
            continue;
        }
        match value {
            0 => {
                x = 0;
                y += 1;
            }
            1 => break,
            2 => {
                x += usize::from(bits.u8(at)?);
                y += usize::from(bits.u8(at + 1)?);
                at += 2;
            }
            _ => {
                let pixels = usize::from(value);
                let bytes = if four { pixels.div_ceil(2) } else { pixels };
                for i in 0..pixels {
                    let index = if four {
                        nibble(bits.u8(at + i / 2)?, i)
                    } else {
                        bits.u8(at + i)?
                    };
                    put(x, y, index);
                    x += 1;
                }
                at += bytes + bytes % 2;
            }
        }
    }
    Ok(out)
}

/// A PNG, JPEG, GIF or other coded picture.
pub(crate) fn decode_stream(
    data: &[u8],
    format: Option<ImageFormat>,
    most: u64,
) -> Result<Bitmap, Fault> {
    const BAD: Fault = Fault::Unsupported("a coded bitmap that cannot be read");
    let reader = || -> Option<ImageReader<Cursor<&[u8]>>> {
        match format {
            Some(format) => Some(ImageReader::with_format(Cursor::new(data), format)),
            None => ImageReader::new(Cursor::new(data))
                .with_guessed_format()
                .ok(),
        }
    };
    let (width, height) = reader().and_then(|r| r.into_dimensions().ok()).ok_or(BAD)?;
    if u64::from(width) * u64::from(height) > most {
        return Err(Fault::Fatal(MetafileError::TooLarge("bitmap pixels")));
    }
    let image = reader().and_then(|r| r.decode().ok()).ok_or(BAD)?;
    Ok(Bitmap {
        width,
        height,
        rgba: image.to_rgba8().into_raw(),
    })
}
