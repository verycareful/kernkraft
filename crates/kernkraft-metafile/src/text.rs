// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text: a line shaped in the faces the font set chooses, and where the GDI
//! text records put it (`ExtTextOut`, [MS-EMF] 2.3.5 and [MS-WMF] 2.3.3).

use std::sync::Arc;

use kernkraft_font::GlyphId;
use kernkraft_scene::{Face, FillRule, Glyph, Paint, Path, Point, Rect, TextSpan, Transform};
use kernkraft_typeset::fonts::{FontRequest, FontSet};
use kernkraft_typeset::script::scripts_of;
use kernkraft_typeset::shape::Features;

use crate::gdi::{Box4, Gdi};
use crate::output::{affine, map_path, size_of, then};
use crate::symbol;
use crate::MetafileError;

/// Shaped advances are in thousandths of the size.
const UNITS: f64 = 1000.0;
/// Where an underline and a line through text lie below the baseline, and how
/// thick they are, in ems: the values PostScript fonts commonly carry.
const UNDERLINE: f64 = 0.1;
const STRIKE: f64 = -0.25;
const THICKNESS: f64 = 0.05;
/// The height in device pixels of a font that names none ([MS-WMF] 2.2.1.2).
const DEFAULT_HEIGHT: f64 = 16.0;
/// Character sets ([MS-WMF] 2.1.1.5) whose bytes are read.
const ANSI: u8 = 0;
const DEFAULT: u8 = 1;
const SYMBOL: u8 = 2;
/// Where symbol fonts keep their characters in the private use area.
const SYMBOL_AREA: u32 = 0xF000;
const SYMBOL_FAMILY: &str = "Symbol";
const SYMBOL_STAND_IN: &str = "Times New Roman";
/// Windows code page 1252 from 0x80 to 0x9F, where it differs from Latin-1.
const CP1252: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

/// Which of a face's shaped glyphs stand for which text.
pub(crate) struct Piece {
    pub face: Arc<Face>,
    /// The glyph, the byte its characters start at, its advance and offsets
    /// in ems.
    pub glyphs: Vec<(GlyphId, usize, f64, f64, f64)>,
    pub right_to_left: bool,
    /// The bytes of the text the piece shows.
    pub text: std::ops::Range<usize>,
}

impl Piece {
    pub fn width(&self) -> f64 {
        self.glyphs.iter().map(|g| g.2).sum()
    }
}

pub(crate) struct Shaped {
    pub pieces: Vec<Piece>,
    /// Of the family's first face, in ems.
    pub ascent: f64,
    pub descent: f64,
}

/// Shapes one line of `text`.
pub(crate) fn shape(
    fonts: &FontSet,
    family: &str,
    bold: bool,
    italic: bool,
    text: &str,
) -> Result<Shaped, MetafileError> {
    let request = |text| FontRequest {
        family,
        bold,
        italic,
        text,
        language: None,
    };
    let primary = fonts
        .choose(&request("a"))?
        .first()
        .map(|(_, id, _)| fonts.face(*id))
        .transpose()?;
    let (ascent, descent) = primary.map_or((0.8, 0.2), |f| (f.ascent(), f.descent()));
    let features = Features {
        kerning: false,
        optional_ligatures: false,
        vertical_forms: false,
        script_level: 0,
    };
    let scripts = scripts_of(text);
    let mut pieces = Vec::new();
    for (range, id, _) in fonts.choose(&request(text))? {
        let face = fonts.face(id)?;
        let mut start = range.start;
        while start < range.end {
            // In order of the text, so each run is found without reading
            // the runs before it again.
            let Ok(first) = scripts.binary_search_by_key(&start, |s| s.0) else {
                break;
            };
            let script = scripts[first].1;
            let end = scripts[first..]
                .iter()
                .find(|&&(at, s)| s != script || at >= range.end)
                .map_or(range.end, |&(at, _)| at.min(range.end));
            let run = text.get(start..end).unwrap_or_default();
            let right_to_left = run.chars().any(|c| {
                matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
            });
            let glyphs = face
                .shaper()
                .shape(run, right_to_left, script, features)?
                .into_iter()
                .map(|g| {
                    (
                        g.glyph,
                        start + g.cluster,
                        g.advance / UNITS,
                        g.x_offset / UNITS,
                        g.y_offset / UNITS,
                    )
                })
                .collect();
            pieces.push(Piece {
                face: Arc::clone(&face),
                glyphs,
                right_to_left,
                text: start..end,
            });
            start = end;
        }
    }
    if pieces.first().is_some_and(|p| p.right_to_left) {
        pieces.reverse();
    }
    Ok(Shaped {
        pieces,
        ascent,
        descent,
    })
}

/// What a text record shows.
pub(crate) enum Content {
    Text(String),
    /// Glyph numbers of the selected font.
    Glyphs(Vec<u16>),
}

pub(crate) struct TextRun {
    pub content: Content,
    /// The reference point, in logical units.
    pub at: Point,
    /// How far each UTF-16 unit, or each glyph, moves the pen.
    pub advances: Option<Vec<Point>>,
    /// A box filled with the background colour first.
    pub opaque: Option<Box4>,
    /// A box the text is cut to.
    pub clip: Option<Box4>,
}

fn box_path(b: Box4) -> Path {
    Path::rect(Rect {
        x: b[0].min(b[2]),
        y: b[1].min(b[3]),
        width: (b[2] - b[0]).abs(),
        height: (b[3] - b[1]).abs(),
    })
}

/// The glyphs of one face and their places in the text's own space.
type Placed = Vec<(Arc<Face>, Vec<(GlyphId, f64, f64)>)>;

impl Gdi<'_> {
    /// The characters of a single byte record.
    pub fn decode(&mut self, bytes: &[u8]) -> String {
        let charset = self.dc.font.charset;
        let mut unread = false;
        let text = bytes
            .iter()
            .map(|&b| match (charset, b) {
                (SYMBOL, _) => char::from_u32(SYMBOL_AREA + u32::from(b)).unwrap_or('\u{FFFD}'),
                (_, 0..=0x7F) => char::from(b),
                (ANSI | DEFAULT, 0x80..=0x9F) => CP1252[usize::from(b - 0x80)],
                (ANSI | DEFAULT, _) => char::from(b),
                _ => {
                    unread = true;
                    '\u{FFFD}'
                }
            })
            .collect();
        if unread {
            self.out.skip(format!("text in character set {charset}"));
        }
        text
    }

    /// The family and characters to set `text` with: its own, or for a
    /// Symbol font that is not here, the Unicode characters it would show in
    /// a font close to its design.
    fn substituted(&mut self, family: &str, text: &str) -> Result<(String, String), MetafileError> {
        if family.eq_ignore_ascii_case(SYMBOL_FAMILY) {
            let choice = self.fonts.choose(&FontRequest {
                family,
                bold: false,
                italic: false,
                text: "\u{F061}",
                language: None,
            })?;
            let there = match choice.first() {
                Some((_, id, _)) => self.fonts.face(*id)?.family().eq_ignore_ascii_case(family),
                None => false,
            };
            if !there {
                self.out
                    .skip("the Symbol font, its characters drawn from another font");
                let text = text.chars().map(symbol::unicode).collect();
                return Ok((SYMBOL_STAND_IN.to_string(), text));
            }
        }
        Ok((family.to_string(), text.to_string()))
    }

    /// Places the glyphs from the left, at `size`, and gives the line's width.
    fn place(
        &mut self,
        run: &TextRun,
        size: f64,
    ) -> Result<Option<(Placed, f64, f64, f64)>, MetafileError> {
        let font = self.dc.font.clone();
        let (bold, italic) = (font.weight >= 600, font.italic);
        let total = run
            .advances
            .as_ref()
            .map(|a| a.iter().map(|p| p.0).sum::<f64>());
        match &run.content {
            Content::Text(text) => {
                let (family, text) = self.substituted(&font.family, text)?;
                let shaped = shape(self.fonts, &family, bold, italic, &text)?;
                // The pen before each byte of the text, from the advances of
                // its UTF-16 units.
                let pens = run.advances.as_ref().map(|advances| {
                    let mut pens = vec![(0.0, 0.0); text.len() + 1];
                    let (mut pen, mut unit) = ((0.0, 0.0), 0);
                    for (at, c) in text.char_indices() {
                        pens[at] = pen;
                        for _ in 0..c.len_utf16() {
                            let a: Point = advances.get(unit).copied().unwrap_or_default();
                            pen = (pen.0 + a.0, pen.1 + a.1);
                            unit += 1;
                        }
                    }
                    pens[text.len()] = pen;
                    pens
                });
                let mut x = 0.0;
                let mut placed = Vec::new();
                for piece in &shaped.pieces {
                    let mut glyphs = Vec::new();
                    let span = pens
                        .as_ref()
                        .map(|pens| (pens[piece.text.start], pens[piece.text.end]));
                    let stretch = match span {
                        Some((from, to)) if piece.right_to_left && piece.width() > 0.0 => {
                            (to.0 - from.0) / (piece.width() * size)
                        }
                        _ => 1.0,
                    };
                    let mut within = 0.0;
                    let mut cluster = None;
                    for &(id, at, advance, dx, dy) in &piece.glyphs {
                        if cluster != Some(at) && !piece.right_to_left && pens.is_some() {
                            within = 0.0;
                        }
                        cluster = Some(at);
                        let pen = match (&pens, span) {
                            (Some(_), Some((from, _))) if piece.right_to_left => from,
                            (Some(pens), _) => pens[at],
                            _ => (x, 0.0),
                        };
                        glyphs.push((
                            id,
                            pen.0 + (within + dx * size) * stretch,
                            // Advances in `y` run upwards, as the records do.
                            -pen.1 - dy * size,
                        ));
                        within += advance * size;
                    }
                    x += piece.width() * size;
                    placed.push((Arc::clone(&piece.face), glyphs));
                }
                let width = total.unwrap_or(x);
                Ok(Some((placed, width, shaped.ascent, shaped.descent)))
            }
            Content::Glyphs(ids) => {
                let choice = self.fonts.choose(&FontRequest {
                    family: &font.family,
                    bold,
                    italic,
                    text: "a",
                    language: None,
                })?;
                let face = choice
                    .first()
                    .map(|(_, id, _)| self.fonts.face(*id))
                    .transpose()?;
                let face = face.filter(|f| f.family().eq_ignore_ascii_case(&font.family));
                let (Some(face), Some(advances), Some(width)) = (face, &run.advances, total) else {
                    self.out
                        .skip("text stored as glyph numbers of a font that is not here");
                    return Ok(None);
                };
                let mut pen = (0.0, 0.0);
                let glyphs = ids
                    .iter()
                    .zip(advances)
                    .map(|(&id, a)| {
                        let at = (GlyphId(id), pen.0, -pen.1);
                        pen = (pen.0 + a.0, pen.1 + a.1);
                        at
                    })
                    .collect();
                let (ascent, descent) = (face.ascent(), face.descent());
                Ok(Some((vec![(face, glyphs)], width, ascent, descent)))
            }
        }
    }

    pub fn text(&mut self, mut run: TextRun) -> Result<(), MetafileError> {
        if self.silent {
            return Ok(());
        }
        if self.bracket {
            self.out.skip("text in a path");
            return Ok(());
        }
        self.flush()?;
        let font = self.dc.font.clone();
        let align = self.dc.align;
        let at_position = align & 1 != 0;
        if at_position {
            run.at = self.dc.position;
        }
        let map = self.map();
        let mut size = font.height.abs();
        if size == 0.0 {
            size = DEFAULT_HEIGHT * self.pixel / size_of(&map).max(f64::MIN_POSITIVE);
        } else if font.height > 0.0 {
            // A positive height is the cell's, ascent and descent together.
            let shaped = shape(
                self.fonts,
                &font.family,
                font.weight >= 600,
                font.italic,
                "",
            )?;
            size /= shaped.ascent + shaped.descent;
        }
        let mut clip = self.dc.clip.clone();
        if let Some(b) = run.opaque {
            let paint = Paint::Solid(self.colour(self.dc.bk_colour));
            let path = map_path(&box_path(b), &map);
            self.out.fill(&clip, path, paint, FillRule::NonZero)?;
        }
        if let Some(b) = run.clip {
            clip.intersect(map_path(&box_path(b), &map))?;
        }
        let Some((placed, width, ascent, descent)) = self.place(&run, size)? else {
            return Ok(());
        };
        let left = match align & 6 {
            2 => -width,
            6 => -width / 2.0,
            _ => 0.0,
        };
        let baseline = match align & 24 {
            24 => 0.0,
            8 => -descent * size,
            _ => ascent * size,
        };
        if at_position {
            match align & 6 {
                0 => self.dc.position.0 += width,
                2 => self.dc.position.0 -= width,
                _ => {}
            }
        }
        // Glyphs stand upright whichever way the mapping mode turns `y`.
        let up = if map.xx * map.yy - map.xy * map.yx < 0.0 {
            -1.0
        } else {
            1.0
        };
        let (sin, cos) = font.escapement.to_radians().sin_cos();
        let turn = affine(cos, -sin, sin, cos, 0.0, 0.0);
        let linear = affine(map.xx, map.yx, map.xy * up, map.yy * up, 0.0, 0.0);
        let (x0, y0) = map.apply(run.at);
        let to: Transform = then(&then(&turn, &linear), &affine(1.0, 0.0, 0.0, 1.0, x0, y0));
        let band = |top: f64, height: f64| {
            map_path(
                &Path::rect(Rect {
                    x: left,
                    y: top,
                    width: width.max(0.0),
                    height,
                }),
                &to,
            )
        };
        if self.dc.opaque && run.opaque.is_none() {
            let paint = Paint::Solid(self.colour(self.dc.bk_colour));
            let cell = band(baseline - ascent * size, (ascent + descent) * size);
            self.out.fill(&clip, cell, paint, FillRule::NonZero)?;
        }
        let paint = Paint::Solid(self.colour(self.dc.text_colour));
        for (face, glyphs) in placed {
            let glyphs = glyphs
                .into_iter()
                .map(|(id, x, y)| Glyph {
                    id,
                    x: left + x,
                    y: baseline + y,
                    size,
                    turn_about: None,
                    text: TextSpan::default(),
                })
                .collect();
            self.out.glyphs(&clip, face, glyphs, paint.clone(), to)?;
        }
        for (wanted, down) in [(font.underline, UNDERLINE), (font.strikeout, STRIKE)] {
            if wanted {
                let line = band(baseline + (down - THICKNESS / 2.0) * size, THICKNESS * size);
                self.out
                    .fill(&clip, line, paint.clone(), FillRule::NonZero)?;
            }
        }
        Ok(())
    }
}
