// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! WMF ([MS-WMF]), EMF ([MS-EMF]), EMF+ ([MS-EMFPLUS]) and SVG pictures,
//! turned into drawing steps. A picture comes from a document nobody
//! vouches for, so every count in it is checked against the bytes there are
//! and against [`Limits`].

mod bytes;
mod dib;
mod draw;
mod emf;
mod emfplus;
mod error;
mod gdi;
mod output;
mod svg;
mod symbol;
mod text;
mod wmf;

pub use error::MetafileError;

use std::io::Read;

use kernkraft_fs::Progress;
use kernkraft_scene::{Bitmap, Step};
use kernkraft_typeset::fonts::FontSet;

/// The most a picture may ask for. The numbers bound memory and time for a
/// hostile picture and are far above what Office writes: the largest
/// metafiles of lecture decks hold under 1 MiB and some thousand records.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Bytes of the picture, unpacked.
    pub bytes: usize,
    /// Segments of all paths drawn.
    pub segments: usize,
    /// Pixels of all bitmaps decoded, four bytes each.
    pub image_pixels: u64,
    /// The longer side, in pixels, an SVG picture is drawn at.
    pub svg_side: u32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            bytes: 64 << 20,
            segments: 4_000_000,
            image_pixels: 64 << 20,
            svg_side: 2048,
        }
    }
}

/// Something in the picture that is not drawn, or not drawn as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub what: String,
    pub count: u32,
}

/// A picture as drawing steps. Its top left corner is at the origin and its
/// size is in points.
pub struct Picture {
    pub steps: Vec<Step>,
    pub width: f64,
    pub height: f64,
    pub skipped: Vec<Skipped>,
}

/// Reads a WMF, EMF or SVG picture, compressed (`.wmz`, `.emz`, `.svgz`) or
/// not. Metafile text is set in the faces `fonts`
/// chooses; an SVG's, in the fonts installed. `progress` is asked between
/// records whether to stop.
pub fn read(
    bytes: &[u8],
    fonts: &FontSet,
    limits: &Limits,
    progress: &dyn Progress,
) -> Result<Picture, MetafileError> {
    let unpacked;
    let mut bytes = bytes;
    if bytes.starts_with(&GZIP) {
        unpacked = unpack(bytes, limits.bytes)?;
        bytes = &unpacked;
    }
    if bytes.len() > limits.bytes {
        return Err(MetafileError::TooLarge("bytes"));
    }
    if progress.is_cancelled() {
        return Err(MetafileError::Cancelled);
    }
    match kind(bytes) {
        Some(Kind::Wmf) => wmf::play(bytes, fonts, limits, progress),
        Some(Kind::Emf) => emf::play(bytes, fonts, limits, progress),
        Some(Kind::Svg) => svg::draw(bytes, limits),
        None => Err(MetafileError::Unknown),
    }
}

/// What [`read`] takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Wmf,
    Emf,
    /// Markup, which [`svg_bitmap`] tells to be SVG or not.
    Svg,
}

/// The kind of an uncompressed picture, told from its first bytes.
pub fn kind(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(&wmf::PLACEABLE.to_le_bytes()) || wmf::is_header(bytes) {
        Some(Kind::Wmf)
    } else if emf::is_header(bytes) {
        Some(Kind::Emf)
    } else if svg::is_markup(bytes) {
        Some(Kind::Svg)
    } else {
        None
    }
}

/// An SVG picture as pixels, clear where it paints nothing.
pub fn svg_bitmap(bytes: &[u8], limits: &Limits) -> Result<Bitmap, MetafileError> {
    let drawn = kernkraft_thumb::draw_svg_bytes(bytes, limits.svg_side)?;
    Ok(Bitmap {
        width: drawn.image_width,
        height: drawn.image_height,
        rgba: drawn.rgba,
    })
}

/// The first bytes of a gzip stream (RFC 1952, 2.3.1).
const GZIP: [u8; 2] = [0x1F, 0x8B];

/// The stream unpacked, refused past `most` bytes.
fn unpack(bytes: &[u8], most: usize) -> Result<Vec<u8>, MetafileError> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take((most as u64).saturating_add(1))
        .read_to_end(&mut out)
        .map_err(MetafileError::Compressed)?;
    if out.len() > most {
        return Err(MetafileError::TooLarge("bytes"));
    }
    Ok(out)
}
