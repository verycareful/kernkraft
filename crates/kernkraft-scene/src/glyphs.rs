// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Glyph outlines, each read from its face once and kept. A painter that draws
//! the same path again, as it does for every letter a keystroke leaves as it
//! was, keeps what Skia made of it, on a GPU above all.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use kernkraft_font::{Program, Segment as GlyphSegment};
use skia_safe::Path as SkiaPath;

use crate::error::SceneError;
use crate::path::{FillRule, Path};
use crate::prepare::skia;
use crate::scene::Glyph;
use crate::Face;

/// The most outlines kept. A deck in Latin letters uses a few hundred and one
/// in Chinese or Japanese some thousands, of about a kilobyte each; past this
/// all are let go and read again as they are needed.
const MOST: usize = 1 << 14;

struct Outline {
    /// Holds the face's address, so that no other face takes it.
    _face: Weak<Face>,
    /// None for a glyph that draws nothing, such as a space.
    path: Option<SkiaPath>,
}

#[derive(Default)]
pub(crate) struct Outlines {
    held: HashMap<(usize, u16), Outline>,
    /// How many outlines have been read from a face.
    #[cfg(test)]
    pub read: usize,
}

impl Outlines {
    /// The outline of each of `glyphs`, one em high with `y` down and its
    /// origin at zero.
    pub fn of(
        &mut self,
        face: &Arc<Face>,
        glyphs: &[Glyph],
    ) -> Result<Vec<Option<SkiaPath>>, SceneError> {
        let at = Arc::as_ptr(face) as usize;
        if self.held.len() > MOST {
            self.held.clear();
        }
        let mut program = None;
        glyphs
            .iter()
            .map(|glyph| {
                let key = (at, glyph.id.0);
                if let Some(outline) = self.held.get(&key) {
                    return Ok(outline.path.clone());
                }
                let program = match &mut program {
                    Some(program) => program,
                    None => {
                        let (data, index) = face.program();
                        let parsed = Program::parse(data, index)?;
                        program.insert(parsed.with_variations(face.variations())?)
                    }
                };
                // One damaged outline in a font must not take the text, and the
                // object with it, off the slide.
                let path = read(program, glyph).unwrap_or_else(|_| missing());
                #[cfg(test)]
                {
                    self.read += 1;
                }
                let outline = Outline {
                    _face: Arc::downgrade(face),
                    path: path.clone(),
                };
                self.held.insert(key, outline);
                Ok(path)
            })
            .collect()
    }
}

/// The box drawn for a glyph whose outline cannot be read, in ems with `y`
/// down: a frame, the second contour cutting out the first.
fn missing() -> Option<SkiaPath> {
    let mut path = Path::new();
    for (left, top, right, bottom) in [MISSING_OUTER, MISSING_INNER] {
        path.move_to((left, top));
        path.line_to((right, top));
        path.line_to((right, bottom));
        path.line_to((left, bottom));
        path.close();
    }
    skia(&path, FillRule::EvenOdd)
}

const MISSING_OUTER: (f64, f64, f64, f64) = (0.05, -0.7, 0.45, 0.0);
const MISSING_INNER: (f64, f64, f64, f64) = (0.1, -0.65, 0.4, -0.05);

fn read(program: &Program<'_>, glyph: &Glyph) -> Result<Option<SkiaPath>, SceneError> {
    let [a, b, c, d, e, f] = program.font_matrix().map(f64::from);
    let em = |p: kernkraft_font::Point| {
        let (u, v) = (f64::from(p.x), f64::from(p.y));
        (a * u + c * v + e, -(b * u + d * v + f))
    };
    let mut path = Path::new();
    for segment in program.outline(glyph.id)?.segments {
        match segment {
            GlyphSegment::MoveTo(p) => path.move_to(em(p)),
            GlyphSegment::LineTo(p) => path.line_to(em(p)),
            GlyphSegment::QuadTo(c, p) => path.quad_to(em(c), em(p)),
            GlyphSegment::CubicTo(g, h, p) => path.cubic_to(em(g), em(h), em(p)),
            GlyphSegment::Close => path.close(),
        }
    }
    Ok(skia(&path, FillRule::NonZero))
}
