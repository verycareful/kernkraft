// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Runs of characters: each operator and sign an atom of its own, the letters
//! and digits between them shaped together.

use kernkraft_font::GlyphId;
use kernkraft_typeset::fonts::FontRequest;
use kernkraft_typeset::paragraph::RAISED_SIZE;
use kernkraft_typeset::shape::Features;
use unicode_script::Script;

use crate::chars::{class, shown, Class};
use crate::font::face_ink;
use crate::model::MathRun;
use crate::MathError;

use super::{Atom, Layouter, MathBox, MathGlyph, Style};

/// The thousandths of the size shaping gives distances in.
const GLYPH_UNITS: f64 = 1000.0;

impl Layouter<'_> {
    pub(super) fn run(
        &self,
        run: &MathRun,
        style: Style,
        atoms: &mut Vec<Atom>,
    ) -> Result<(), MathError> {
        let first = atoms.len();
        if run.style.normal {
            let atom = self.text(&run.text, run.properties, style, true)?;
            atoms.push(atom);
        } else {
            let mut ordinary = String::new();
            for c in run.text.chars() {
                let c = shown(c, run.style);
                let class = if run.style.literal {
                    Class::Ordinary
                } else {
                    class(c)
                };
                if class == Class::Ordinary {
                    ordinary.push(c);
                    continue;
                }
                if !ordinary.is_empty() {
                    atoms.push(self.text(&ordinary, run.properties, style, false)?);
                    ordinary.clear();
                }
                let mut atom =
                    self.text(c.encode_utf8(&mut [0; 4]), run.properties, style, false)?;
                atom.left = class;
                atom.right = class;
                atoms.push(atom);
            }
            if !ordinary.is_empty() {
                atoms.push(self.text(&ordinary, run.properties, style, false)?);
            }
        }
        if run.break_before {
            if let Some(atom) = atoms.get_mut(first) {
                atom.break_before = true;
            }
        }
        Ok(())
    }

    /// `text` shaped as one atom: in the maths font, or, `ordinary`, in the
    /// run's own.
    pub(super) fn text(
        &self,
        text: &str,
        properties: usize,
        style: Style,
        ordinary: bool,
    ) -> Result<Atom, MathError> {
        let run = self.text_style(properties);
        let full = self.size(properties, style);
        // A run PowerPoint raises or lowers by its own `baseline` is set as
        // the same text outside an equation would be.
        let baseline = run.map_or(0.0, |run| run.baseline);
        let size = if baseline == 0.0 {
            full
        } else {
            full * RAISED_SIZE
        };
        let raise = baseline / 100.0 * full;
        let request = match run.filter(|_| ordinary) {
            Some(run) => FontRequest {
                family: &run.family,
                bold: run.bold,
                italic: run.italic,
                text,
                language: run.language.as_deref(),
            },
            None => FontRequest {
                family: self.font.face.family(),
                bold: false,
                italic: false,
                text,
                language: None,
            },
        };
        let features = Features {
            kerning: true,
            optional_ligatures: false,
            vertical_forms: false,
            script_level: if ordinary { 0 } else { style.level },
        };
        let mut boxed = MathBox::default();
        let mut pen = 0.0;
        let mut last: Option<(GlyphId, bool)> = None;
        let mut count = 0;
        for (range, id, _) in self.fonts.choose(&request)? {
            let face = self.fonts.face(id)?;
            let script = if ordinary {
                Script::Common
            } else {
                Script::Unknown
            };
            let glyphs = face.shaper().shape(&text[range], false, script, features)?;
            for glyph in glyphs {
                let ink = face_ink(&face, glyph.glyph);
                let x = pen + glyph.x_offset * size / GLYPH_UNITS;
                let y = -glyph.y_offset * size / GLYPH_UNITS - raise;
                boxed.ascent = boxed.ascent.max(ink.up * size - y);
                boxed.descent = boxed.descent.max(ink.down * size + y);
                boxed.glyphs.push(MathGlyph {
                    face: id,
                    id: glyph.glyph,
                    x,
                    y,
                    size,
                    properties,
                });
                pen += glyph.advance * size / GLYPH_UNITS;
                last = Some((glyph.glyph, id == self.font.id));
                count += 1;
            }
        }
        boxed.width = pen;
        let mathematical = last.filter(|&(_, own)| own).map(|(glyph, _)| glyph);
        let italic = mathematical.map_or(0.0, |g| self.font.italics_correction(g) * size);
        Ok(Atom {
            boxed,
            left: Class::Ordinary,
            right: Class::Ordinary,
            em: size,
            glyph: mathematical.filter(|_| count == 1),
            italic,
            break_before: false,
            pieces: Vec::new(),
        })
    }
}
