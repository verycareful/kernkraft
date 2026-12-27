// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A face loaded for shaping and drawing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use kernkraft_font::{FaceInfo, Variations};
use skrifa::raw::types::Tag;
use skrifa::raw::{FontRef, TableProvider};
use skrifa::MetadataProvider;

use super::{EmbeddedFont, Reason};
use crate::shape::Shaper;
use crate::TypesetError;

/// `OS/2` `fsType` (OpenType 1.9): the usage permissions, of which editable
/// embedding permits editing, and bitmap embedding only.
const PERMISSIONS: u16 = 0x000F;
const EDITABLE: u16 = 0x0008;
const BITMAPS_ONLY: u16 = 0x0200;
/// The permission that forbids embedding altogether, where it is the only one.
const RESTRICTED: u16 = 0x0002;
const NO_SUBSETTING: u16 = 0x0100;

/// What a font's `fsType` lets a document that is only shown and printed
/// carry of it (OpenType 1.9, `OS/2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Embedding {
    /// The glyphs the document uses.
    Subset,
    /// The font only with all its glyphs.
    Whole,
    /// None of it: the letters go in as outlines.
    Forbidden,
}

/// A face's number in the set that chose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FaceId(usize);

/// One face of a font, ready to shape and draw with.
pub struct Face {
    family: String,
    data: Arc<[u8]>,
    index: u32,
    variations: Variations,
    shaper: Shaper,
    /// How far the face reaches above and below the baseline, in ems, as
    /// its `OS/2` table says for Windows (`usWinAscent`, `usWinDescent`),
    /// or, with no `OS/2` table, its `hhea` table.
    ascent: f64,
    descent: f64,
    /// Glyphs to characters, read when first asked for.
    characters: OnceLock<HashMap<u16, char>>,
}

impl Face {
    fn new(data: Arc<[u8]>, index: u32, variations: Variations) -> Result<Face, TypesetError> {
        let font = FontRef::from_index(&data, index).map_err(|_| TypesetError::Unshapeable)?;
        let units = f64::from(
            font.head()
                .map_err(|_| TypesetError::Unshapeable)?
                .units_per_em(),
        );
        if units == 0.0 {
            return Err(TypesetError::Unshapeable);
        }
        let (ascent, descent) = match font.os2() {
            Ok(os2) => (
                f64::from(os2.us_win_ascent()),
                f64::from(os2.us_win_descent()),
            ),
            Err(_) => {
                let hhea = font.hhea().map_err(|_| TypesetError::Unshapeable)?;
                (
                    f64::from(hhea.ascender().to_i16()),
                    -f64::from(hhea.descender().to_i16()),
                )
            }
        };
        let family = font
            .localized_strings(skrifa::string::StringId::FAMILY_NAME)
            .english_or_first()
            .map(|name| name.chars().collect())
            .unwrap_or_default();
        let shaper = Shaper::new(data.to_vec(), index, &variations)?;
        Ok(Face {
            family,
            data,
            index,
            variations,
            shaper,
            ascent: ascent / units,
            descent: descent / units,
            characters: OnceLock::new(),
        })
    }

    /// The family name of the face's `name` table.
    pub fn family(&self) -> &str {
        &self.family
    }

    /// The font program, and the face's number in it.
    pub fn program(&self) -> (&[u8], u32) {
        (&self.data, self.index)
    }

    /// The variable font instance the face is, if any.
    pub fn variations(&self) -> &Variations {
        &self.variations
    }

    pub fn shaper(&self) -> &Shaper {
        &self.shaper
    }

    /// How far the face reaches above the baseline, in ems.
    pub fn ascent(&self) -> f64 {
        self.ascent
    }

    /// How far the face reaches below the baseline, in ems.
    pub fn descent(&self) -> f64 {
        self.descent
    }

    pub fn embedding(&self) -> Embedding {
        let fs_type = FontRef::from_index(&self.data, self.index)
            .ok()
            .and_then(|font| font.os2().ok().map(|os2| os2.fs_type()))
            // With no `OS/2` table nothing is forbidden (EOT 2.3).
            .unwrap_or(0);
        if fs_type & PERMISSIONS == RESTRICTED || fs_type & BITMAPS_ONLY != 0 {
            Embedding::Forbidden
        } else if fs_type & NO_SUBSETTING != 0 {
            Embedding::Whole
        } else {
            Embedding::Subset
        }
    }

    /// The first character the font's map gives `glyph`, for a glyph drawn
    /// without its text being kept.
    pub fn character_of(&self, glyph: kernkraft_font::GlyphId) -> Option<char> {
        let map = self.characters.get_or_init(|| {
            let mut map = HashMap::new();
            if let Ok(font) = FontRef::from_index(&self.data, self.index) {
                for (code, id) in font.charmap().mappings() {
                    if let (Some(c), Ok(id)) = (char::from_u32(code), u16::try_from(id.to_u32())) {
                        map.entry(id).or_insert(c);
                    }
                }
            }
            map
        });
        map.get(&glyph.0).copied()
    }

    pub(super) fn covers_all(&self, characters: &[char]) -> bool {
        FontRef::from_index(&self.data, self.index).is_ok_and(|font| {
            let map = font.charmap();
            characters
                .iter()
                .all(|&c| map.map(c).is_some_and(|glyph| glyph.to_u32() != 0))
        })
    }
}

/// Why an embedded font may not be used, if it may not.
pub(super) fn refusal(data: &[u8]) -> Option<Reason> {
    let Ok(font) = FontRef::from_index(data, 0) else {
        return Some(Reason::Unreadable);
    };
    // With no `OS/2` table the least restrictive permission holds (EOT 2.3),
    // so nothing refuses the font.
    font.table_data(Tag::new(b"OS/2"))?;
    let Ok(os2) = font.os2() else {
        return Some(Reason::Unreadable);
    };
    let fs_type = os2.fs_type();
    let permissions = fs_type & PERMISSIONS;
    let editable = permissions == 0 || permissions & EDITABLE != 0;
    (!editable || fs_type & BITMAPS_ONLY != 0).then_some(Reason::Restricted)
}

/// What a loaded face is found again by.
#[derive(PartialEq, Eq, Hash)]
enum Key {
    Embedded(usize),
    Installed(PathBuf, u32, Option<u32>),
    Bundled(usize),
}

/// The faces loaded so far.
#[derive(Default)]
pub(super) struct Faces {
    loaded: Vec<Arc<Face>>,
    keys: HashMap<Key, FaceId>,
}

impl Faces {
    pub(super) fn get(&self, id: FaceId) -> Result<Arc<Face>, TypesetError> {
        self.loaded.get(id.0).cloned().ok_or(TypesetError::NoFont)
    }

    fn keep(&mut self, key: Key, face: Face) -> FaceId {
        let id = FaceId(self.loaded.len());
        self.loaded.push(Arc::new(face));
        self.keys.insert(key, id);
        id
    }

    pub(super) fn embedded(&mut self, font: &EmbeddedFont) -> Result<FaceId, TypesetError> {
        // The set holds each embedded font once, at one address.
        let key = Key::Embedded(font.data.as_ptr() as usize);
        if let Some(&id) = self.keys.get(&key) {
            return Ok(id);
        }
        let face = Face::new(font.data.as_slice().into(), 0, Variations::new())?;
        Ok(self.keep(key, face))
    }

    pub(super) fn installed(&mut self, info: &FaceInfo) -> Result<FaceId, TypesetError> {
        let instance = info.instance.as_ref().map(|i| i.number);
        let key = Key::Installed(info.path.clone(), info.index, instance);
        if let Some(&id) = self.keys.get(&key) {
            return Ok(id);
        }
        let data = std::fs::read(&info.path).map_err(|e| TypesetError::FontFile {
            path: info.path.clone(),
            kind: e.kind(),
        })?;
        let variations = info
            .instance
            .as_ref()
            .map(kernkraft_font::Instance::variations)
            .unwrap_or_default();
        let face = Face::new(data.into(), info.index, variations)?;
        Ok(self.keep(key, face))
    }

    pub(super) fn bundled(&mut self, data: &'static [u8]) -> Result<FaceId, TypesetError> {
        let key = Key::Bundled(data.as_ptr() as usize);
        if let Some(&id) = self.keys.get(&key) {
            return Ok(id);
        }
        let face = Face::new(data.into(), 0, Variations::new())?;
        Ok(self.keep(key, face))
    }
}
