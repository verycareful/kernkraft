// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a binary glTF 2.0 asset (GLB; glTF 2.0 specification, 4, 'GLB File
//! Format Specification'). Only what is inside the file is read: a buffer or
//! image outside it is an error, so opening a deck never reaches for another
//! file or the network.

mod build;
mod data;
mod json;

use crate::{Error, Model};
use kernkraft_fs::Progress;

/// What a model may not exceed, so that a small hostile file cannot make Kern
/// use unbounded memory or time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelLimits {
    /// The file itself.
    pub file_bytes: usize,
    /// Vertices of all primitives together; each takes about 100 bytes here.
    pub vertices: usize,
    /// Triangles of all primitives together; each is rasterised per view.
    pub triangles: usize,
    pub nodes: usize,
    /// Pixels of all textures together, at four bytes each.
    pub texture_pixels: u64,
    /// Numbers in all animation keys together.
    pub animation_values: usize,
}

impl Default for ModelLimits {
    /// Far above PowerPoint's own stock models (tens of thousands of
    /// triangles), and within a phone's memory.
    fn default() -> Self {
        Self {
            file_bytes: 256 << 20,
            vertices: 2_000_000,
            triangles: 2_000_000,
            nodes: 20_000,
            texture_pixels: 64 << 20,
            animation_values: 8_000_000,
        }
    }
}

const MAGIC: &[u8; 4] = b"glTF";
const VERSION: u32 = 2;
/// The header: magic, version and length.
const HEADER: usize = 12;
/// A chunk's length and type.
const CHUNK_HEADER: usize = 8;
const JSON_CHUNK: u32 = 0x4E4F_534A;
const BINARY_CHUNK: u32 = 0x004E_4942;

/// The little-endian 32-bit number at `at`.
fn word(bytes: &[u8], at: usize) -> Result<u32, Error> {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or(Error::Truncated)
}

/// The JSON chunk and, where the file has one, the binary chunk.
fn chunks(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>), Error> {
    if bytes.get(..4) != Some(MAGIC) {
        return Err(Error::NotGlb);
    }
    if word(bytes, 4)? != VERSION {
        return Err(Error::Model("only glTF version 2 can be read"));
    }
    let length = word(bytes, 8)? as usize;
    let bytes = bytes.get(..length).ok_or(Error::Truncated)?;
    let mut json = None;
    let mut binary = None;
    let mut at = HEADER;
    while at < bytes.len() {
        let size = word(bytes, at)? as usize;
        let kind = word(bytes, at + 4)?;
        let start = at + CHUNK_HEADER;
        let end = start.checked_add(size).ok_or(Error::Truncated)?;
        let chunk = bytes.get(start..end).ok_or(Error::Truncated)?;
        match kind {
            JSON_CHUNK if at == HEADER => json = Some(chunk),
            BINARY_CHUNK if binary.is_none() => binary = Some(chunk),
            // Unknown chunks are skipped, as the specification asks.
            _ => {}
        }
        at = end;
    }
    Ok((
        json.ok_or(Error::Model("the file has no JSON chunk"))?,
        binary,
    ))
}

/// The model in a GLB file. `progress` is asked between its parts whether to
/// stop.
pub fn read_glb(
    bytes: &[u8],
    limits: &ModelLimits,
    progress: &dyn Progress,
) -> Result<Model, Error> {
    if progress.is_cancelled() {
        return Err(Error::Cancelled);
    }
    if bytes.len() > limits.file_bytes {
        return Err(Error::TooLarge("the file"));
    }
    let (json, binary) = chunks(bytes)?;
    let root: json::Root = serde_json::from_slice(json).map_err(|e| Error::Json(e.to_string()))?;
    build::model(&root, binary, limits, progress)
}
