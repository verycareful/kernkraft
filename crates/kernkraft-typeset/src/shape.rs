// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Shaping a run of text with a font's own tables: the choice and placing of
//! its glyphs (OpenType 1.9, `GSUB` and `GPOS`), done by `harfrust`, the
//! Rust port of HarfBuzz. A run is text of one direction and one script.

use harfrust::{Buffer, Direction, Feature, Font, ShapeOptions, ShaperFont, Tag};
use kernkraft_font::{GlyphId, Variations};
use unicode_script::Script;

use crate::TypesetError;

/// The features of the ligatures a font offers and a text may be set
/// without, which letter spacing parts (CSS Text Module Level 3, 8.2.1).
const OPTIONAL_LIGATURES: [&[u8; 4]; 5] = [b"liga", b"clig", b"dlig", b"hlig", b"calt"];

/// Distances are given in thousandths of the font size, the glyph space of
/// ISO 32000-1, 9.2.4.
const GLYPH_UNITS: f64 = 1000.0;

/// A glyph of a shaped run, placed: distances are in thousandths of a text
/// space unit at a size of 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapedGlyph {
    pub glyph: GlyphId,
    /// The byte of the run's text at which the characters the glyph is one
    /// of start. Glyphs of one such group share it.
    pub cluster: usize,
    /// How far the glyph moves the pen.
    pub advance: f64,
    /// Where the glyph is drawn from the pen.
    pub x_offset: f64,
    pub y_offset: f64,
}

/// What of a font's features a run is shaped with, beside those its script
/// requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Features {
    pub kerning: bool,
    /// The ligatures a text may be set without.
    pub optional_ligatures: bool,
    /// The forms punctuation and brackets take in vertical text (`vert`).
    pub vertical_forms: bool,
    /// How deep in subscripts and superscripts mathematics stands, whose
    /// glyphs a maths font draws apart for small sizes (`ssty`): 0 for text.
    pub script_level: u8,
}

/// A font program ready to shape with.
pub struct Shaper {
    font: Font,
}

impl Shaper {
    /// A shaper of face `index` of `program`, at the instance `variations`
    /// picks.
    pub fn new(
        program: Vec<u8>,
        index: u32,
        variations: &Variations,
    ) -> Result<Shaper, TypesetError> {
        let font = Font::new(program, index).ok_or(TypesetError::Unshapeable)?;
        let font = if variations.is_empty() {
            font
        } else {
            let settings = variations
                .settings()
                .iter()
                .map(|(tag, value)| (Tag::new(tag), *value));
            font.instance_builder().variations(settings).build()
        };
        Ok(Shaper { font })
    }

    /// The glyphs that show `text`, a run of `script` read right to left or
    /// not, in the order they stand on the line from the left.
    pub fn shape(
        &self,
        text: &str,
        right_to_left: bool,
        script: Script,
        features: Features,
    ) -> Result<Vec<ShapedGlyph>, TypesetError> {
        let failed = |what: &dyn std::fmt::Display| TypesetError::Shaping(what.to_string());
        let mut buffer = Buffer::new();
        buffer.push_str(text);
        buffer.set_direction(if right_to_left {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        let tag = <[u8; 4]>::try_from(script.short_name().as_bytes()).ok();
        if let Some(tag) =
            tag.filter(|_| !matches!(script, Script::Common | Script::Inherited | Script::Unknown))
        {
            buffer.set_script(harfrust::Script::from_iso15924_tag(Tag::new(&tag)));
        }
        let off = |tag: &[u8; 4]| Feature::new(Tag::new(tag), 0, ..);
        let mut settings: Vec<Feature> = Vec::new();
        if !features.optional_ligatures {
            settings.extend(OPTIONAL_LIGATURES.iter().map(|&tag| off(tag)));
        }
        if features.vertical_forms {
            settings.push(Feature::new(Tag::new(b"vert"), 1, ..));
        }
        if features.script_level > 0 {
            let level = u32::from(features.script_level);
            settings.push(Feature::new(Tag::new(b"ssty"), level, ..));
        }
        if !features.kerning {
            settings.push(off(b"kern"));
        }
        harfrust::shape(
            &ShaperFont::new(&self.font),
            &mut buffer,
            ShapeOptions::new().features(&settings),
        )
        .map_err(|error| failed(&error))?;
        let units = self.font.units_per_em();
        if units == 0 {
            return Err(failed(&"the font has no units per em"));
        }
        let scale = GLYPH_UNITS / f64::from(units);
        buffer
            .glyph_infos()
            .iter()
            .zip(buffer.glyph_positions())
            .map(|(info, position)| {
                Ok(ShapedGlyph {
                    glyph: GlyphId(u16::try_from(info.glyph_id).map_err(|e| failed(&e))?),
                    cluster: info.cluster as usize,
                    advance: f64::from(position.x_advance) * scale,
                    x_offset: f64::from(position.x_offset) * scale,
                    y_offset: f64::from(position.y_offset) * scale,
                })
            })
            .collect()
    }
}
