// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! EMF+ text: a string set in a box, and glyphs placed one by one
//! (`EmfPlusDrawString`, 2.3.4.14, and `DrawDriverString`, 2.3.4.6).

use std::sync::Arc;

use kernkraft_font::GlyphId;
use kernkraft_scene::{Face, FillRule, Glyph, Paint, Path, Rect, TextSpan, Transform};
use kernkraft_typeset::fonts::FontRequest;

use super::objects::{Font, Object, StringFormat};
use super::read::{matrix, points, rect, Coding};
use super::{unit_pixels, Plus, IS_COLOUR};
use crate::bytes::Bytes;
use crate::gdi::Gdi;
use crate::output::{map_path, then};
use crate::text::{shape, Piece};
use crate::MetafileError;

/// `StringFormat` flags (2.1.2.8).
const NO_WRAP: u32 = 0x1000;
const NO_CLIP: u32 = 0x4000;
/// `DriverStringOptions` flags (2.1.2.3).
const CHARACTERS: u32 = 0x1;
const ADVANCES: u32 = 0x4;
/// Where the underline and the line through lie below the baseline, and
/// their thickness, in ems.
const UNDERLINE: f64 = 0.1;
const STRIKE: f64 = -0.25;
const THICKNESS: f64 = 0.05;

impl Plus {
    /// The font in place `id` and its em in world units.
    fn font(&self, gdi: &mut Gdi<'_>, id: u32) -> Option<(Font, f64)> {
        let object = self.object(id);
        let Some(Object::Font(font)) = object.as_deref() else {
            gdi.out.skip("a text in a font never made");
            return None;
        };
        let page = self.page().1;
        // A size in world units is the em; any other is a length on the
        // device.
        let em = if font.unit == 0 || page == 0.0 {
            font.size
        } else {
            font.size * unit_pixels(font.unit, self.dpi.1) / page
        };
        Some((font.clone(), em.abs()))
    }

    fn text_paint(&self, gdi: &mut Gdi<'_>, flags: u16, brush: u32) -> Option<Paint> {
        if flags & IS_COLOUR != 0 {
            let [b, g, r, a] = brush.to_le_bytes();
            Some(Paint::Solid(kernkraft_scene::Rgba { r, g, b, a }))
        } else {
            let brush = self.brush(gdi, brush)?;
            Some(self.paint(gdi, &brush))
        }
    }

    pub(super) fn string(
        &mut self,
        gdi: &mut Gdi<'_>,
        flags: u16,
        data: Bytes<'_>,
    ) -> Result<(), MetafileError> {
        let Some((font, em)) = self.font(gdi, u32::from(flags & 0xFF)) else {
            return Ok(());
        };
        let format = match self.object(data.u32(4)?).as_deref() {
            Some(Object::Format(format)) => *format,
            _ => StringFormat::default(),
        };
        let length = data.u32(8)? as usize;
        let area = rect(data, 12, false)?;
        let text = String::from_utf16_lossy(&data.utf16(28, length)?);
        let Some(paint) = self.text_paint(gdi, flags, data.u32(0)?) else {
            return Ok(());
        };
        let width = |gdi: &Gdi<'_>, line: &str| -> Result<f64, MetafileError> {
            let shaped = shape(gdi.fonts, &font.family, font.bold, font.italic, line)?;
            Ok(shaped.pieces.iter().map(Piece::width).sum::<f64>() * em)
        };
        // Lines end at line ends, and at spaces where the box is too narrow.
        let wraps = format.flags & NO_WRAP == 0 && area.width > 0.0;
        let room = area.width - 2.0 * format.leading * em;
        let mut lines: Vec<(String, f64)> = Vec::new();
        for paragraph in text.lines() {
            let mut line = String::new();
            let mut taken = 0.0;
            for word in paragraph.split_inclusive(' ') {
                let long = width(gdi, word.trim_end())?;
                if wraps && !line.is_empty() && taken + long > room {
                    let end = line.trim_end().to_string();
                    let w = width(gdi, &end)?;
                    lines.push((end, w));
                    line.clear();
                    taken = 0.0;
                }
                line.push_str(word);
                taken += width(gdi, word)?;
            }
            let w = width(gdi, &line)?;
            lines.push((line, w));
        }
        let metrics = shape(gdi.fonts, &font.family, font.bold, font.italic, "")?;
        let height = (metrics.ascent + metrics.descent) * em;
        let spare = area.height - height * lines.len() as f64;
        let mut top = area.y
            + match format.down {
                1 => spare / 2.0,
                2 => spare,
                _ => 0.0,
            };
        let mut clip = self.state.clip.clone();
        let map = self.map(gdi);
        if format.flags & NO_CLIP == 0 && area.width > 0.0 && area.height > 0.0 {
            clip.intersect(map_path(&Path::rect(area), &map))?;
        }
        for (line, w) in lines {
            let left = area.x
                + match format.across {
                    1 => (area.width - w) / 2.0,
                    2 => area.width - w - format.leading * em,
                    _ => format.leading * em,
                };
            let baseline = top + metrics.ascent * em;
            let mut x = left;
            for piece in shape(gdi.fonts, &font.family, font.bold, font.italic, &line)?.pieces {
                let glyphs = piece
                    .glyphs
                    .iter()
                    .map(|&(id, _, advance, dx, dy)| {
                        let glyph = Glyph {
                            id,
                            x: x + dx * em,
                            y: baseline - dy * em,
                            size: em,
                            turn_about: None,
                            text: TextSpan::default(),
                        };
                        x += advance * em;
                        glyph
                    })
                    .collect();
                gdi.out
                    .glyphs(&clip, piece.face, glyphs, paint.clone(), map)?;
            }
            for (wanted, down) in [(font.underline, UNDERLINE), (font.strikeout, STRIKE)] {
                if wanted {
                    let band = Path::rect(Rect {
                        x: left,
                        y: baseline + (down - THICKNESS / 2.0) * em,
                        width: w,
                        height: THICKNESS * em,
                    });
                    gdi.out.fill(
                        &clip,
                        map_path(&band, &map),
                        paint.clone(),
                        FillRule::NonZero,
                    )?;
                }
            }
            top += height;
        }
        Ok(())
    }

    pub(super) fn driver_string(
        &mut self,
        gdi: &mut Gdi<'_>,
        flags: u16,
        data: Bytes<'_>,
    ) -> Result<(), MetafileError> {
        let Some((font, em)) = self.font(gdi, u32::from(flags & 0xFF)) else {
            return Ok(());
        };
        let options = data.u32(4)?;
        let has_matrix = data.u32(8)? != 0;
        let count = data.u32(12)? as usize;
        let units = data.utf16(16, count)?;
        let placed = if options & ADVANCES != 0 {
            count.min(1)
        } else {
            count
        };
        let (places, after) = points(data, 16 + 2 * count, placed, Coding::Floats)?;
        let mut own = Transform::default();
        if has_matrix {
            own = matrix(data, after)?;
        }
        let Some(paint) = self.text_paint(gdi, flags, data.u32(0)?) else {
            return Ok(());
        };
        let choice = gdi.fonts.choose(&FontRequest {
            family: &font.family,
            bold: font.bold,
            italic: font.italic,
            text: "a",
            language: None,
        })?;
        let Some((_, face_id, _)) = choice.first() else {
            return Ok(());
        };
        let face: Arc<Face> = gdi.fonts.face(*face_id)?;
        // Glyph numbers mean nothing in another font.
        if options & CHARACTERS == 0 && !face.family().eq_ignore_ascii_case(&font.family) {
            gdi.out
                .skip("text stored as glyph numbers of a font that is not here");
            return Ok(());
        }
        let map = then(&own, &self.map(gdi));
        let mut pen = places.first().copied().unwrap_or_default();
        let mut glyphs = Vec::with_capacity(count);
        let mut others: Vec<(Arc<Face>, Glyph)> = Vec::new();
        for (index, &unit) in units.iter().enumerate() {
            let at = places.get(index).copied().unwrap_or(pen);
            let (of, id, advance) = if options & CHARACTERS != 0 {
                let character = char::from_u32(u32::from(unit)).unwrap_or('\u{FFFD}');
                let text = character.to_string();
                let shaped = shape(gdi.fonts, &font.family, font.bold, font.italic, &text)?;
                let Some(piece) = shaped.pieces.first() else {
                    continue;
                };
                let id = piece.glyphs.first().map_or(GlyphId(0), |g| g.0);
                (Arc::clone(&piece.face), id, piece.width())
            } else {
                (Arc::clone(&face), GlyphId(unit), 0.0)
            };
            if options & ADVANCES != 0 && options & CHARACTERS == 0 {
                gdi.out.skip("glyph numbers placed by their own widths");
                return Ok(());
            }
            let glyph = Glyph {
                id,
                x: at.0,
                y: at.1,
                size: em,
                turn_about: None,
                text: TextSpan::default(),
            };
            pen = (at.0 + advance * em, at.1);
            if Arc::ptr_eq(&of, &face) {
                glyphs.push(glyph);
            } else {
                others.push((of, glyph));
            }
        }
        gdi.out
            .glyphs(&self.state.clip, face, glyphs, paint.clone(), map)?;
        for (face, glyph) in others {
            gdi.out
                .glyphs(&self.state.clip, face, vec![glyph], paint.clone(), map)?;
        }
        Ok(())
    }
}
