// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Glyphs made as tall or as wide as what they stand around.

use kernkraft_font::GlyphId;

use crate::font::Stretched;

use super::{Layouter, MathBox, MathGlyph};

impl Layouter<'_> {
    /// An up-and-down stretched glyph, its bottom at `bottom`.
    pub(super) fn upright(
        &self,
        stretched: &Stretched,
        bottom: f64,
        size: f64,
        properties: usize,
    ) -> MathBox {
        let mut boxed = MathBox::default();
        for piece in &stretched.pieces {
            let ink = self.font.ink(piece.glyph);
            // Pieces are stacked from the bottom, each standing on its own
            // ink.
            let y = bottom - (piece.at + ink.down) * size;
            boxed.glyphs.push(MathGlyph {
                face: self.font.id,
                id: piece.glyph,
                x: 0.0,
                y,
                size,
                properties,
            });
            boxed.width = boxed.width.max(ink.advance * size);
            boxed.ascent = boxed.ascent.max(ink.up * size - y);
            boxed.descent = boxed.descent.max(ink.down * size + y);
        }
        boxed
    }

    /// A side-to-side stretched glyph, its ink starting at `x` 0 and its
    /// baseline at `y` 0, with the ink's height above and below.
    pub(super) fn across(&self, stretched: &Stretched, size: f64, properties: usize) -> MathBox {
        let mut boxed = MathBox::default();
        let start = stretched
            .pieces
            .first()
            .map_or(0.0, |p| self.font.ink(p.glyph).left);
        for piece in &stretched.pieces {
            let ink = self.font.ink(piece.glyph);
            let x = (piece.at - start) * size;
            boxed.glyphs.push(MathGlyph {
                face: self.font.id,
                id: piece.glyph,
                x,
                y: 0.0,
                size,
                properties,
            });
            boxed.width = boxed.width.max(x + ink.right * size);
            boxed.ascent = boxed.ascent.max(ink.up * size);
            boxed.descent = boxed.descent.max(ink.down * size);
        }
        boxed
    }

    /// The glyph made at least `target` tall, centered on the line `middle`
    /// above the baseline.
    pub(super) fn centered(
        &self,
        glyph: GlyphId,
        target: f64,
        middle: f64,
        size: f64,
        properties: usize,
    ) -> MathBox {
        let stretched = self.font.stretched(glyph, false, target / size);
        let height = stretched.length * size;
        let mut placed = MathBox::default();
        let bottom = height / 2.0 - middle;
        let boxed = self.upright(&stretched, bottom, size, properties);
        placed.put(boxed, 0.0, 0.0);
        placed
    }
}
