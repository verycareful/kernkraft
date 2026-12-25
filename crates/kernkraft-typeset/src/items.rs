// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A paragraph's text made ready to set: capitals applied, cut into stretches
//! of one run, direction, script and face, and shaped.

use std::ops::Range;
use std::sync::Arc;

use kernkraft_font::GlyphId;
use unicode_bidi::{BidiInfo, Level};
use unicode_script::Script;

use crate::cjk::has_cjk;
use crate::fonts::{Face, FaceId, FontRequest, FontSet};
use crate::frame::Upright;
use crate::line_break::{HARD_BREAKS, SOFT_HYPHEN};
use crate::paragraph::{Caps, Inline, Run, OBJECT, SINGLE_LINE};
use crate::script::{self, is_cursive};
use crate::shape::Features;
use crate::TypesetError;

/// The size superscript and subscript glyphs are drawn at, as a part of the
/// run's size, as PowerPoint's PDF export shows it.
const RAISED_SIZE: f64 = 2.0 / 3.0;
/// The size the capitals that stand for small letters are drawn at, as a
/// part of the run's size, as PowerPoint's PDF export shows small capitals.
const SMALL_CAPITAL: f64 = 0.8;
/// The glyph space shaping gives distances in: thousandths of the size.
const GLYPH_UNITS: f64 = 1000.0;
/// The hyphen shown where a line breaks at a soft hyphen.
const HYPHEN: &str = "-";
/// The line break a box's parts are set apart with.
const BROKEN: char = '\u{b}';
/// The character whose face a box's run is measured by.
const STRUT: &str = "x";
/// Languages that write a dotted capital I (Unicode 16.0, 3.13, `SpecialCasing`).
const DOTTED_I: [&str; 2] = ["tr", "az"];

/// The text of a paragraph's runs as it is shown.
pub(crate) struct Shown {
    pub text: String,
    /// The bytes of `text` each run is.
    pub spans: Vec<Range<usize>>,
    /// For the start of each character of `text`, and for its end, the byte
    /// of the runs' own text it stands for.
    origin: Vec<usize>,
    /// The bytes of `text` that are small capitals, in order.
    small: Vec<Range<usize>>,
    /// The byte of `text` each part of a box stands at, and the part.
    pub objects: Vec<(usize, usize)>,
    /// A part asked for a line break after it, which is made when something
    /// follows: at the end of a paragraph it would leave an empty line.
    break_owed: bool,
}

impl Shown {
    pub(crate) fn new(runs: &[Run]) -> Shown {
        let mut shown = Shown {
            text: String::new(),
            spans: Vec::with_capacity(runs.len()),
            origin: Vec::new(),
            small: Vec::new(),
            objects: Vec::new(),
            break_owed: false,
        };
        let mut offset = 0;
        for run in runs {
            let from = shown.text.len();
            if let Some(inline) = &run.inline {
                shown.push_object(inline, offset);
                offset += run.text.len();
                shown.spans.push(from..shown.text.len());
                continue;
            }
            for c in run.text.chars() {
                shown.pay_break(offset);
                match run.caps {
                    Caps::None => shown.push(c, offset),
                    Caps::All => shown.push_capital(c, run, offset),
                    // Only small letters are made smaller capitals.
                    Caps::Small if c.to_uppercase().eq(std::iter::once(c)) => shown.push(c, offset),
                    Caps::Small => {
                        let at = shown.text.len();
                        shown.push_capital(c, run, offset);
                        match shown.small.last_mut() {
                            Some(last) if last.end == at => last.end = shown.text.len(),
                            _ => shown.small.push(at..shown.text.len()),
                        }
                    }
                }
                offset += c.len_utf8();
            }
            shown.spans.push(from..shown.text.len());
        }
        shown.origin.push(offset);
        shown
    }

    /// One object character for each part of a box, all standing for the
    /// one the run holds, with line breaks where the box asks for them.
    fn push_object(&mut self, inline: &Inline, origin: usize) {
        for (part, held) in inline.parts.iter().enumerate() {
            self.pay_break(origin);
            let broken = self.text.ends_with(BROKEN) || self.text.is_empty();
            if held.new_line && !broken {
                self.push(BROKEN, origin);
            }
            self.objects.push((self.text.len(), part));
            self.push(OBJECT, origin);
            self.break_owed = held.ends_line;
        }
    }

    /// Makes the line break a box part asked for, before what follows it.
    fn pay_break(&mut self, origin: usize) {
        if std::mem::take(&mut self.break_owed) {
            self.push(BROKEN, origin);
        }
    }

    /// The part of a box that stands at byte `at`.
    pub(crate) fn part_at(&self, at: usize) -> Option<usize> {
        self.objects
            .binary_search_by_key(&at, |&(byte, _)| byte)
            .ok()
            .map(|index| self.objects[index].1)
    }

    fn push_capital(&mut self, c: char, run: &Run, origin: usize) {
        if c == 'i' && writes_dotted_i(run) {
            self.push('\u{130}', origin);
        } else {
            c.to_uppercase().for_each(|u| self.push(u, origin));
        }
    }

    /// The parts of `range` that are all small capitals or all not, and which
    /// each is.
    fn by_size(&self, range: Range<usize>) -> Vec<(Range<usize>, bool)> {
        let mut parts = Vec::new();
        let mut at = range.start;
        for small in &self.small {
            let (from, to) = (small.start.max(at), small.end.min(range.end));
            if from < to {
                if at < from {
                    parts.push((at..from, false));
                }
                parts.push((from..to, true));
                at = to;
            }
        }
        if at < range.end {
            parts.push((at..range.end, false));
        }
        parts
    }

    fn push(&mut self, c: char, origin: usize) {
        self.text.push(c);
        self.origin
            .extend(std::iter::repeat_n(origin, c.len_utf8()));
    }

    /// The byte of the runs' own text that byte `at` of the shown text
    /// stands for.
    pub(crate) fn origin(&self, at: usize) -> usize {
        self.origin.get(at).copied().unwrap_or_default()
    }
}

fn writes_dotted_i(run: &Run) -> bool {
    run.language.as_deref().is_some_and(|tag| {
        let primary = tag.split('-').next().unwrap_or_default();
        DOTTED_I.iter().any(|l| primary.eq_ignore_ascii_case(l))
    })
}

/// A stretch of the shown text set with one run's style and one face, in one
/// script and direction.
pub(crate) struct Item {
    pub range: Range<usize>,
    pub level: Level,
    pub script: Script,
    pub run: usize,
    pub id: FaceId,
    pub face: Arc<Face>,
    /// Whether the stretch is of small capitals.
    pub small: bool,
}

/// A glyph of a shaped stretch: distances in points.
#[derive(Debug, Clone)]
pub(crate) struct Shaped {
    pub face: FaceId,
    pub glyph: GlyphId,
    /// The byte of the shown text the glyph's characters start at.
    pub cluster: usize,
    pub run: usize,
    pub size: f64,
    /// How far the glyph moves the pen, letter spacing included.
    pub advance: f64,
    pub x_offset: f64,
    /// Upwards from the baseline, the run's own raise included.
    pub rise: f64,
    /// Whether the glyph stands upright in a turned line.
    pub upright: bool,
    /// The part of the run's box the place is for; it has no glyph of its
    /// own.
    pub object: Option<usize>,
}

/// Whether a character is never drawn: a control, a line or paragraph
/// separator or a soft hyphen.
fn hidden(c: char) -> bool {
    c.is_control() || HARD_BREAKS.contains(&c) || c == SOFT_HYPHEN
}

/// A paragraph ready to be cut into lines.
pub(crate) struct Text<'a> {
    pub shown: &'a Shown,
    pub runs: &'a [Run],
    pub directions: &'a BidiInfo<'a>,
    /// The face each run's family is set in, which its lines are measured
    /// by.
    pub primary: Vec<Arc<Face>>,
    pub items: Vec<Item>,
    upright: Upright,
}

impl<'a> Text<'a> {
    pub(crate) fn new(
        shown: &'a Shown,
        runs: &'a [Run],
        directions: &'a BidiInfo<'a>,
        fonts: &FontSet,
        upright: Upright,
    ) -> Result<Text<'a>, TypesetError> {
        let mut primary = Vec::with_capacity(runs.len());
        let mut faces: Vec<(Range<usize>, usize, FaceId)> = Vec::new();
        for (index, (run, span)) in runs.iter().zip(&shown.spans).enumerate() {
            let request = FontRequest {
                family: &run.font.family,
                bold: run.font.bold,
                italic: run.font.italic,
                text: &shown.text[span.clone()],
                language: run.language.as_deref(),
            };
            primary.push(fonts.primary(&request)?);
            if run.inline.is_some() {
                // A box draws none of its run's characters.
                let strut = FontRequest {
                    text: STRUT,
                    ..request
                };
                if let Some(&(_, id, _)) = fonts.choose(&strut)?.first() {
                    faces.push((span.clone(), index, id));
                }
                continue;
            }
            for (range, id, _) in fonts.choose(&request)? {
                faces.push((span.start + range.start..span.start + range.end, index, id));
            }
        }
        let mut items = Vec::new();
        let scripts = script::runs(&shown.text, &directions.levels);
        let mut at = 0;
        for (range, level, script) in scripts {
            while at < faces.len() && faces[at].0.end <= range.start {
                at += 1;
            }
            for (face_range, run, id) in faces[at..].iter().take_while(|f| f.0.start < range.end) {
                let held = range.start.max(face_range.start)..range.end.min(face_range.end);
                let face = fonts.face(*id)?;
                for (range, small) in shown.by_size(held) {
                    items.push(Item {
                        range,
                        level,
                        script,
                        run: *run,
                        id: *id,
                        face: face.clone(),
                        small,
                    });
                }
            }
        }
        Ok(Text {
            shown,
            runs,
            directions,
            primary,
            items,
            upright,
        })
    }

    pub(crate) fn as_str(&self) -> &'a str {
        &self.shown.text
    }

    /// The glyphs of the bytes `range`, all of them of `item`, from the left.
    pub(crate) fn shape(
        &self,
        item: &Item,
        range: &Range<usize>,
        right_to_left: bool,
    ) -> Result<Vec<Shaped>, TypesetError> {
        let text = &self.as_str()[range.clone()];
        self.shape_as(item, text, range.start, right_to_left)
    }

    /// The hyphen that ends a line broken at the soft hyphen at byte `at`,
    /// of `item`.
    pub(crate) fn hyphen(&self, item: &Item, at: usize) -> Result<Vec<Shaped>, TypesetError> {
        let mut glyphs = self.shape_as(item, HYPHEN, 0, false)?;
        for glyph in &mut glyphs {
            glyph.cluster = at;
        }
        Ok(glyphs)
    }

    fn shape_as(
        &self,
        item: &Item,
        text: &str,
        offset: usize,
        right_to_left: bool,
    ) -> Result<Vec<Shaped>, TypesetError> {
        let run = &self.runs[item.run];
        if let Some(inline) = &run.inline {
            return Ok(boxes(self.shown, item, inline, run.size, text, offset));
        }
        let mut size = if run.baseline == 0.0 {
            run.size
        } else {
            run.size * RAISED_SIZE
        };
        if item.small {
            size *= SMALL_CAPITAL;
        }
        let features = Features {
            kerning: run.kern,
            optional_ligatures: false,
            vertical_forms: self.upright == Upright::EastAsian,
            script_level: 0,
        };
        let glyphs = item
            .face
            .shaper()
            .shape(text, right_to_left, item.script, features)?;
        let points = size / GLYPH_UNITS;
        let spacing = if is_cursive(item.script) {
            0.0
        } else {
            run.spacing
        };
        let raise = run.baseline / 100.0 * run.size;
        let mut shaped: Vec<Shaped> = Vec::with_capacity(glyphs.len());
        for (index, glyph) in glyphs.iter().enumerate() {
            let first = text[glyph.cluster..].chars().next();
            // A tab is not drawn, but holds the place its stop gives it.
            let tab = first == Some('\t');
            if !tab && first.is_some_and(hidden) {
                continue;
            }
            // Letter spacing follows the last glyph of a character's group.
            let last = glyphs
                .get(index + 1)
                .is_none_or(|next| next.cluster != glyph.cluster);
            let upright = !tab
                && match self.upright {
                    Upright::None => false,
                    Upright::EastAsian => text[glyph.cluster..]
                        .chars()
                        .next()
                        .is_some_and(|c| has_cjk(c.encode_utf8(&mut [0; 4]))),
                    Upright::All => true,
                };
            let natural = glyph.advance * points;
            // Letters one above another each take a line's height down the
            // column, whatever their width, and stand in the middle of it.
            let stacked = self.upright == Upright::All && !tab;
            let (advance, middle) = if stacked {
                let cell = if last { SINGLE_LINE * size } else { 0.0 };
                (cell, (cell - natural) / 2.0)
            } else {
                (natural, 0.0)
            };
            shaped.push(Shaped {
                face: item.id,
                glyph: glyph.glyph,
                cluster: offset + glyph.cluster,
                run: item.run,
                size,
                advance: if tab {
                    0.0
                } else {
                    advance + if last { spacing } else { 0.0 }
                },
                x_offset: glyph.x_offset * points + if last { middle } else { 0.0 },
                upright,
                rise: glyph.y_offset * points + raise,
                object: None,
            });
        }
        Ok(shaped)
    }
}

/// The places of the parts of a box in `text`, which starts at byte `offset`
/// of the shown text.
fn boxes(
    shown: &Shown,
    item: &Item,
    inline: &Inline,
    size: f64,
    text: &str,
    offset: usize,
) -> Vec<Shaped> {
    let scale = size / inline.size;
    text.char_indices()
        .filter_map(|(at, _)| {
            let part = shown.part_at(offset + at)?;
            let held = inline.parts.get(part)?;
            Some(Shaped {
                face: item.id,
                glyph: GlyphId(0),
                cluster: offset + at,
                run: item.run,
                size,
                advance: held.width * scale,
                x_offset: 0.0,
                rise: 0.0,
                upright: false,
                object: Some(part),
            })
        })
        .collect()
}
