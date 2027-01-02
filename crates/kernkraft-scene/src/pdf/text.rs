// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Letters written as text (ISO 32000-1, 9), so that they can be found,
//! selected and read out. A font goes in as the subset used, as its `fsType`
//! allows; one that may not be embedded leaves its letters as outlines.

use std::sync::Arc;

use kernkraft_font::{GlyphId, Program};
use kernkraft_pdf::font::FontEmbedder;
use kernkraft_typeset::fonts::Embedding;

use crate::geometry::{self, Transform};
use crate::paint::Paint;
use crate::path::{FillRule, Path};
use crate::scene::{Glyph, Step};
use crate::{prepare, Face, SceneError};

use super::content::{text_string, Content};
use super::draw::{from_outline, Writer};

/// Text rendering modes (9.3.6).
const UNSEEN: f64 = 3.0;
const AS_CLIP: f64 = 7.0;

/// A face the document draws in, and its subset where it may have one.
pub(super) struct Font {
    face: Arc<Face>,
    pub embedder: Option<FontEmbedder>,
}

fn embedder(face: &Face) -> Result<Option<FontEmbedder>, SceneError> {
    let allowed = face.embedding();
    if allowed == Embedding::Forbidden {
        return Ok(None);
    }
    let (data, index) = face.program();
    // A program that cannot be cut down (a bare CFF, a bitmap font) has no
    // place in the file: its letters are drawn instead.
    let Ok(mut font) = FontEmbedder::with_variations(data.to_vec(), index, face.variations())
    else {
        return Ok(None);
    };
    if allowed == Embedding::Whole {
        for glyph in 0..Program::parse(data, index)?.glyph_count() {
            font.add_glyph(GlyphId(glyph), None)?;
        }
    }
    Ok(Some(font))
}

impl Writer<'_> {
    fn font_of(&mut self, face: &Arc<Face>) -> Result<usize, SceneError> {
        if let Some(found) = self.fonts.iter().position(|f| Arc::ptr_eq(&f.face, face)) {
            return Ok(found);
        }
        self.fonts.push(Font {
            face: face.clone(),
            embedder: embedder(face)?,
        });
        Ok(self.fonts.len() - 1)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn glyphs(
        &mut self,
        out: &mut Content,
        step: &Step,
        face: &Arc<Face>,
        glyphs: &[Glyph],
        text: &str,
        paint: &Paint,
        transform: &Transform,
        place: &Transform,
    ) -> Result<(), SceneError> {
        if glyphs.is_empty() {
            return Ok(());
        }
        let font = self.font_of(face)?;
        if self.fonts[font].embedder.is_none() {
            return self.outlined(out, step, face, glyphs, paint, transform, place);
        }
        let bounds = prepare::bounds(std::slice::from_ref(step))?;
        out.save()?;
        match paint {
            Paint::Solid(colour) => {
                self.colour(out, *colour, false)?;
                self.letters(out, font, glyphs, text, transform, None)?;
            }
            _ => {
                self.letters(out, font, glyphs, text, transform, Some(AS_CLIP))?;
                self.paint_over(out, paint, bounds, place)?;
            }
        }
        out.restore()
    }

    /// One text object of the glyphs, each cluster of which stands for its
    /// span of `text`.
    fn letters(
        &mut self,
        out: &mut Content,
        font: usize,
        glyphs: &[Glyph],
        text: &str,
        transform: &Transform,
        mode: Option<f64>,
    ) -> Result<(), SceneError> {
        let face = self.fonts[font].face.clone();
        let Some(embedder) = self.fonts[font].embedder.as_mut() else {
            return Ok(());
        };
        out.op(&[], "BT")?;
        if let Some(mode) = mode {
            out.op(&[mode], "Tr")?;
        }
        out.font(&format!("F{font}"))?;
        let upright = Transform {
            yy: -1.0,
            ..Transform::default()
        };
        for cluster in glyphs.chunk_by(|a, b| a.text == b.text && a.text.end > a.text.start) {
            let span = cluster[0].text;
            let stands_for = text
                .get(span.start as usize..span.end as usize)
                .filter(|t| !t.is_empty());
            let mut codes = Vec::with_capacity(cluster.len());
            for (place, glyph) in cluster.iter().enumerate() {
                let said = match stands_for {
                    Some(all) => (place == 0).then(|| all.to_owned()),
                    // A bullet, or a letter drawn without its text.
                    None => face.character_of(glyph.id).map(String::from),
                };
                codes.push(embedder.add_glyph(glyph.id, said.as_deref())?);
            }
            // Where the glyphs do not say the characters by themselves, the
            // characters are written beside them (14.9.4).
            let beside = stands_for.filter(|all| {
                codes.len() > 1 || codes.first().and_then(|&c| embedder.text_of(c)) != Some(all)
            });
            if let Some(all) = beside {
                out.marked("Span", &format!("<< /ActualText {} >>", text_string(all)))?;
            }
            for (glyph, code) in cluster.iter().zip(codes) {
                let m = geometry::then(
                    &geometry::then(&upright, &prepare::placing(glyph)),
                    transform,
                );
                out.op(&[m.xx, m.yx, m.xy, m.yy, m.x0, m.y0], "Tm")?;
                out.show(code)?;
            }
            if beside.is_some() {
                out.op(&[], "EMC")?;
            }
        }
        out.op(&[], "ET")
    }

    /// Letters as the shapes of their outlines; a font with none, such as one
    /// of colour pictures, is drawn as a picture.
    #[allow(clippy::too_many_arguments)]
    fn outlined(
        &mut self,
        out: &mut Content,
        step: &Step,
        face: &Arc<Face>,
        glyphs: &[Glyph],
        paint: &Paint,
        transform: &Transform,
        place: &Transform,
    ) -> Result<(), SceneError> {
        let mut all = Path::new();
        for (glyph, outline) in glyphs.iter().zip(self.painter.outlines_of(face, glyphs)?) {
            let Some(outline) = outline else { continue };
            let to = geometry::then(&prepare::placing(glyph), transform);
            all.segments
                .extend(from_outline(&outline).mapped(|p| to.apply(p)).segments);
        }
        if all.segments.is_empty() {
            return self.whole(out, step, place);
        }
        self.fill(out, &all, paint, FillRule::NonZero, place)
    }

    /// The letters among `steps` written unseen, over a picture of them.
    pub fn unseen(&mut self, out: &mut Content, steps: &[Step]) -> Result<(), SceneError> {
        for step in steps {
            match step {
                Step::Glyphs {
                    face,
                    glyphs,
                    text,
                    transform,
                    ..
                } => {
                    let font = self.font_of(face)?;
                    out.save()?;
                    self.letters(out, font, glyphs, text, transform, Some(UNSEEN))?;
                    out.restore()?;
                }
                Step::Group { steps, .. } => self.unseen(out, steps)?,
                _ => {}
            }
        }
        Ok(())
    }
}
