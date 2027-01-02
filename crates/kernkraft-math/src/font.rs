// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a mathematics font says of itself: the constants, the larger forms
//! and the pieces of stretched glyphs, and how its glyphs lean (the `MATH`
//! table of OpenType 1.9.1).

use std::sync::Arc;

use kernkraft_font::GlyphId;
use kernkraft_typeset::fonts::{Face, FaceId, FontRequest, FontSet};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::pen::ControlBoundsPen;
use skrifa::outline::DrawSettings;
use skrifa::raw::tables::math::{Math, MathConstant, MathKernCorner, PartFlags, StretchAxis};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider};

use crate::MathError;

/// The family mathematics is set in where a run names none that serves, and
/// the bundled font that serves where that one has no `MATH` table.
pub(crate) const OFFICE_FAMILY: &str = "Cambria Math";
const BUNDLED_FAMILY: &str = "STIX Two Math";

/// A character every mathematics font has, to choose the face by.
const PROBE: &str = "\u{1D465}";

/// How far a glyph reaches, in ems: its advance, and the box of its ink, `up`
/// and `down` from the baseline.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Ink {
    pub advance: f64,
    pub left: f64,
    pub right: f64,
    pub up: f64,
    pub down: f64,
}

/// One glyph of a stretched one, `at` ems from where the whole starts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Piece {
    pub glyph: GlyphId,
    pub at: f64,
}

/// A glyph made at least as long as was asked, or the longest the font has.
#[derive(Debug, Clone)]
pub(crate) struct Stretched {
    pub pieces: Vec<Piece>,
    /// Its length along the stretched axis, in ems.
    pub length: f64,
    pub assembled: bool,
}

/// A face with a `MATH` table.
pub(crate) struct MathFont {
    pub id: FaceId,
    pub face: Arc<Face>,
    units: f64,
}

impl MathFont {
    /// The face `family` stands for, if it sets mathematics, else the
    /// bundled one.
    pub(crate) fn new(fonts: &FontSet, family: &str) -> Result<MathFont, MathError> {
        for family in [family, BUNDLED_FAMILY] {
            let chosen = fonts.choose(&FontRequest {
                family,
                bold: false,
                italic: false,
                text: PROBE,
                language: None,
            })?;
            let Some(&(_, id, _)) = chosen.first() else {
                continue;
            };
            let face = fonts.face(id)?;
            let (data, index) = face.program();
            let Ok(font) = FontRef::from_index(data, index) else {
                continue;
            };
            let usable = font.math().is_ok_and(|m| m.math_constants().is_ok());
            let Ok(head) = font.head() else {
                continue;
            };
            if usable && head.units_per_em() != 0 {
                let units = f64::from(head.units_per_em());
                return Ok(MathFont { id, face, units });
            }
        }
        Err(MathError::NoMathFont)
    }

    fn font(&self) -> Option<FontRef<'_>> {
        let (data, index) = self.face.program();
        FontRef::from_index(data, index).ok()
    }

    fn math(&self) -> Option<(FontRef<'_>, Math<'_>)> {
        let font = self.font()?;
        let math = font.math().ok()?;
        Some((font, math))
    }

    /// A constant that is a distance, in ems.
    pub(crate) fn length(&self, constant: MathConstant) -> f64 {
        self.raw(constant) / self.units
    }

    /// A constant that is a percentage, as a share of one.
    pub(crate) fn percent(&self, constant: MathConstant) -> f64 {
        self.raw(constant) / 100.0
    }

    /// The height of an operator set in display style, in ems. The known
    /// builds of Cambria Math hold this and the smallest delimited formula
    /// the wrong way round.
    pub(crate) fn display_operator_height(&self) -> f64 {
        let swapped = self
            .math()
            .is_some_and(|(_, m)| m.has_swapped_min_heights());
        self.length(if swapped {
            MathConstant::DelimitedSubFormulaMinHeight
        } else {
            MathConstant::DisplayOperatorMinHeight
        })
    }

    fn raw(&self, constant: MathConstant) -> f64 {
        self.math()
            .and_then(|(_, m)| m.math_constants().ok())
            .map_or(0.0, |c| f64::from(c.constant(constant)))
    }

    pub(crate) fn glyph(&self, c: char) -> Option<GlyphId> {
        let glyph = self.font()?.charmap().map(c)?;
        u16::try_from(glyph.to_u32()).ok().map(GlyphId)
    }

    pub(crate) fn ink(&self, glyph: GlyphId) -> Ink {
        let Some(font) = self.font() else {
            return Ink::default();
        };
        ink(&font, self.units, glyph)
    }

    /// How far the glyph leans past its advance, in ems.
    pub(crate) fn italics_correction(&self, glyph: GlyphId) -> f64 {
        let value = self.math().and_then(|(_, m)| {
            let info = m.math_glyph_info().ok()?;
            let table = info.math_italics_correction_info()?.ok()?;
            table.correction(skrifa::raw::types::GlyphId::new(glyph.0.into()))
        });
        value.map_or(0.0, |v| f64::from(v) / self.units)
    }

    /// Where an accent sits over the glyph, from its left, in ems.
    pub(crate) fn accent_attachment(&self, glyph: GlyphId) -> Option<f64> {
        let (_, math) = self.math()?;
        let table = math
            .math_glyph_info()
            .ok()?
            .math_top_accent_attachment()?
            .ok()?;
        table
            .attachment(skrifa::raw::types::GlyphId::new(glyph.0.into()))
            .map(|v| f64::from(v) / self.units)
    }

    /// The kern of one corner of the glyph at `height` ems above the
    /// baseline, in ems.
    pub(crate) fn kern(&self, glyph: GlyphId, corner: MathKernCorner, height: f64) -> f64 {
        let value = self.math().and_then(|(_, m)| {
            let info = m.math_glyph_info().ok()?.math_kern_info()?.ok()?;
            let kern = info.kern(skrifa::raw::types::GlyphId::new(glyph.0.into()), corner)?;
            kern.kerning((height * self.units).round() as i32)
        });
        value.map_or(0.0, |v| f64::from(v) / self.units)
    }

    /// `glyph` made at least `length` ems long up and down, or, `across`,
    /// from side to side: its first larger form that is, or else one built
    /// from its pieces.
    pub(crate) fn stretched(&self, glyph: GlyphId, across: bool, length: f64) -> Stretched {
        let ink = self.ink(glyph);
        let own = if across {
            ink.advance.max(ink.right - ink.left)
        } else {
            ink.up + ink.down
        };
        let mut best = Stretched {
            pieces: vec![Piece { glyph, at: 0.0 }],
            length: own,
            assembled: false,
        };
        if own >= length {
            return best;
        }
        let Some((_, math)) = self.math() else {
            return best;
        };
        let Ok(variants) = math.math_variants() else {
            return best;
        };
        let axis = if across {
            StretchAxis::Horizontal
        } else {
            StretchAxis::Vertical
        };
        let id = skrifa::raw::types::GlyphId::new(glyph.0.into());
        let Some(construction) = variants.glyph_construction(id, axis) else {
            return best;
        };
        for variant in construction.math_glyph_variant_records() {
            let size = f64::from(variant.advance_measurement().to_u16()) / self.units;
            best = Stretched {
                pieces: vec![Piece {
                    glyph: GlyphId(variant.variant_glyph().to_u16()),
                    at: 0.0,
                }],
                length: size,
                assembled: false,
            };
            if size >= length {
                return best;
            }
        }
        let Some(Ok(assembly)) = construction.glyph_assembly() else {
            return best;
        };
        let parts: Vec<Part> = assembly
            .part_records()
            .iter()
            .map(|p| Part {
                glyph: GlyphId(p.glyph_id().to_u16()),
                start: f64::from(p.start_connector_length().to_u16()) / self.units,
                end: f64::from(p.end_connector_length().to_u16()) / self.units,
                advance: f64::from(p.full_advance().to_u16()) / self.units,
                extender: p.part_flags().contains(PartFlags::EXTENDER_FLAG),
            })
            .collect();
        let overlap = f64::from(variants.min_connector_overlap().to_u16()) / self.units;
        assemble(&parts, overlap, length).unwrap_or(best)
    }
}

/// The ink of a glyph of `font`, in ems.
fn ink(font: &FontRef<'_>, units: f64, glyph: GlyphId) -> Ink {
    let id = skrifa::GlyphId::new(glyph.0.into());
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let advance = f64::from(metrics.advance_width(id).unwrap_or_default()) / units;
    // Only TrueType outlines state their bounds; others are measured.
    let bounds = metrics.bounds(id).or_else(|| {
        let mut pen = ControlBoundsPen::new();
        let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
        font.outline_glyphs()
            .get(id)?
            .draw(settings, &mut pen)
            .ok()?;
        pen.bounding_box()
    });
    bounds.map_or(
        Ink {
            advance,
            ..Ink::default()
        },
        |b| Ink {
            advance,
            left: f64::from(b.x_min) / units,
            right: f64::from(b.x_max) / units,
            up: f64::from(b.y_max) / units,
            down: -f64::from(b.y_min) / units,
        },
    )
}

/// The ink of a glyph of any face, for text that is not mathematics.
pub(crate) fn face_ink(face: &Face, glyph: GlyphId) -> Ink {
    let (data, index) = face.program();
    let Ok(font) = FontRef::from_index(data, index) else {
        return Ink::default();
    };
    let Ok(head) = font.head() else {
        return Ink::default();
    };
    match head.units_per_em() {
        0 => Ink::default(),
        units => ink(&font, f64::from(units), glyph),
    }
}

/// The most times extending pieces are repeated: a length past any slide, at
/// any size, for any font whose pieces have a length.
const MOST_REPEATS: usize = 512;

#[derive(Debug, Clone, Copy)]
struct Part {
    glyph: GlyphId,
    start: f64,
    end: f64,
    advance: f64,
    extender: bool,
}

/// The pieces joined, with their extenders repeated until they reach
/// `length`, overlapping no less than the font asks and no more than their
/// connectors allow (OpenType 1.9.1, `MATH`, glyph assembly).
fn assemble(parts: &[Part], min_overlap: f64, length: f64) -> Option<Stretched> {
    let repeats = if parts.iter().any(|p| p.extender) {
        MOST_REPEATS
    } else {
        0
    };
    let mut chosen: Vec<Part> = Vec::new();
    for count in 0..=repeats {
        chosen = parts
            .iter()
            .flat_map(|&part| {
                let times = if part.extender { count } else { 1 };
                std::iter::repeat_n(part, times)
            })
            .collect();
        let longest: f64 = chosen.iter().map(|p| p.advance).sum::<f64>()
            - min_overlap * chosen.len().saturating_sub(1) as f64;
        if longest >= length {
            break;
        }
    }
    if chosen.is_empty() {
        return None;
    }
    let total: f64 = chosen.iter().map(|p| p.advance).sum();
    let joints = chosen.len() - 1;
    let allowed = chosen
        .windows(2)
        .map(|pair| pair[0].end.min(pair[1].start))
        .fold(f64::INFINITY, f64::min);
    let overlap = if joints == 0 {
        0.0
    } else {
        ((total - length) / joints as f64)
            .min(allowed)
            .max(min_overlap)
    };
    let mut pieces = Vec::with_capacity(chosen.len());
    let mut at = 0.0;
    for part in &chosen {
        pieces.push(Piece {
            glyph: part.glyph,
            at,
        });
        at += part.advance - overlap;
    }
    Some(Stretched {
        pieces,
        length: total - overlap * joints as f64,
        assembled: true,
    })
}
