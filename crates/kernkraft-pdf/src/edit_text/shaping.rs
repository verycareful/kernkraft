// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Setting a line of new text in an embedded face, shaped: the line is cut
//! into runs of one direction (UAX #9) and one script (UAX #24), each run
//! is shaped, and the groups of glyphs are placed in the order the line
//! shows them (UAX #9, L2). The groups are given back in the order their
//! characters were typed in, which is the order they are written in, as for
//! [`super::arrange`].
//!
//! A group (a cluster) is the glyphs that stand for one run of characters: a
//! letter, a ligature, a letter with its marks, a syllable that was
//! reordered.

use std::ops::Range;

use kernkraft_typeset::mirror::{is_mirrored, mirror_of};
use kernkraft_typeset::script::{self, is_cursive};
use kernkraft_typeset::shape::{Features, ShapedGlyph, Shaper};
use unicode_bidi::{BidiInfo, Level};
use unicode_script::Script;

use crate::PdfError;

/// A group of glyphs placed on its line.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Cluster {
    /// The characters the glyphs stand for.
    pub text: String,
    /// The glyphs in the order they stand from the left, each with its
    /// distance from the left edge of the line, in text space units.
    pub glyphs: Vec<(ShapedGlyph, f64)>,
    /// Whether the run is read right to left.
    pub right_to_left: bool,
    /// Whether the letters are written joined: letter spacing is left out.
    pub cursive: bool,
}

/// A line as it is shown.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Line {
    /// The groups in the order their characters were typed in.
    pub clusters: Vec<Cluster>,
    /// The width of the line, in text space units.
    pub width: f64,
    /// Whether the line's paragraph is right to left.
    pub right_to_left: bool,
}

/// What lines are shaped and measured with.
pub(super) struct Setter<'a> {
    pub shaper: &'a Shaper,
    /// The font size, the character spacing (`Tc`) and the horizontal
    /// scaling (`Tz` over 100).
    pub size: f64,
    pub spacing: f64,
    pub scaling: f64,
}

impl Setter<'_> {
    /// The width of `text` set as a line of its own.
    pub(super) fn width(&self, text: &str) -> Result<f64, PdfError> {
        let info = BidiInfo::new(text, None);
        Ok(self.line(&info, text, 0..text.len())?.width)
    }

    /// The line that is `range` of `text`, which `info` was made from. A
    /// paragraph's level is its first strong character's (UAX #9, P2, P3).
    ///
    /// [`PdfError::MirroredGlyphNotSet`] for a character that is mirrored
    /// in a right-to-left run and has no mirror image.
    pub(super) fn line(
        &self,
        info: &BidiInfo<'_>,
        text: &str,
        range: Range<usize>,
    ) -> Result<Line, PdfError> {
        let line = &text[range.clone()];
        let paragraph = info
            .paragraphs
            .iter()
            .rfind(|paragraph| paragraph.range.start <= range.start);
        let Some(paragraph) = paragraph.filter(|_| !line.is_empty()) else {
            return Ok(Line {
                clusters: Vec::new(),
                width: 0.0,
                right_to_left: false,
            });
        };
        let levels = info.reordered_levels(paragraph, range.clone());

        let runs = script::runs(line, &levels[range.clone()]);

        let mut shaped: Vec<Vec<Cluster>> = Vec::with_capacity(runs.len());
        for (run, level, script) in &runs {
            shaped.push(self.run(&line[run.clone()], level.is_rtl(), *script)?);
        }

        let run_levels: Vec<Level> = runs.iter().map(|&(_, level, _)| level).collect();
        let mut pen = 0.0;
        for index in BidiInfo::reorder_visual(&run_levels) {
            // A run's clusters stand from the left in the order its glyphs
            // came out; in logical order a right-to-left run is the reverse.
            let right_to_left = runs[index].1.is_rtl();
            let count = shaped[index].len();
            for step in 0..count {
                let at = if right_to_left {
                    count - 1 - step
                } else {
                    step
                };
                pen = self.place(&mut shaped[index][at], pen);
            }
        }
        Ok(Line {
            clusters: shaped.into_iter().flatten().collect(),
            width: pen,
            right_to_left: paragraph.level.is_rtl(),
        })
    }

    /// Puts `cluster`, whose glyphs' distances are still zero, at `left`,
    /// and gives where the next one starts.
    fn place(&self, cluster: &mut Cluster, left: f64) -> f64 {
        let unit = self.size / 1000.0 * self.scaling;
        let mut pen = left;
        for (glyph, at) in &mut cluster.glyphs {
            *at = pen + glyph.x_offset * unit;
            pen += glyph.advance * unit;
        }
        if cluster.cursive {
            pen
        } else {
            pen + self.spacing * self.scaling
        }
    }

    /// The clusters of one run, in logical order, not yet placed.
    fn run(
        &self,
        run: &str,
        right_to_left: bool,
        script: Script,
    ) -> Result<Vec<Cluster>, PdfError> {
        if right_to_left {
            if let Some(character) = run
                .chars()
                .find(|&c| is_mirrored(c) && mirror_of(c).is_none())
            {
                return Err(PdfError::MirroredGlyphNotSet { character });
            }
        }
        let features = Features {
            kerning: true,
            optional_ligatures: self.spacing == 0.0,
            vertical_forms: false,
            script_level: 0,
        };
        let glyphs = self
            .shaper
            .shape(run, right_to_left, script, features)
            .map_err(PdfError::from)?;
        let mut starts: Vec<usize> = glyphs.iter().map(|glyph| glyph.cluster).collect();
        starts.sort_unstable();
        starts.dedup();
        let cursive = is_cursive(script);
        let mut clusters = Vec::with_capacity(starts.len());
        for (index, &start) in starts.iter().enumerate() {
            // A character the shaper left no glyph for goes with the group
            // before it, or, at the start, the first.
            let from = if index == 0 { 0 } else { start };
            let to = starts.get(index + 1).copied().unwrap_or(run.len());
            clusters.push(Cluster {
                text: run[from..to].to_owned(),
                glyphs: glyphs
                    .iter()
                    .filter(|glyph| glyph.cluster == start)
                    .map(|&glyph| (glyph, 0.0))
                    .collect(),
                right_to_left,
                cursive,
            });
        }
        Ok(clusters)
    }
}
