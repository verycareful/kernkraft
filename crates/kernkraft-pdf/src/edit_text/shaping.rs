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

use unicode_bidi::{BidiInfo, Level};
use unicode_normalization::char::is_combining_mark;
use unicode_script::{Script, UnicodeScript};

use super::arrange::{is_mirrored, mirror_of};
use crate::font::shape::{ShapedGlyph, Shaper};
use crate::PdfError;

/// The scripts HarfBuzz gives a shaper of their own, so that a glyph for
/// each character does not show their text (`harfrust` 0.15,
/// `ot/shaper/mod.rs`, `categorize`). Hebrew and Hangul are not among them:
/// only their marks and their conjoining jamo need shaping.
const SHAPED_SCRIPTS: &[Script] = &[
    Script::Adlam,
    Script::Ahom,
    Script::Arabic,
    Script::Balinese,
    Script::Batak,
    Script::Bengali,
    Script::Bhaiksuki,
    Script::Brahmi,
    Script::Buginese,
    Script::Buhid,
    Script::Chakma,
    Script::Cham,
    Script::Chorasmian,
    Script::Devanagari,
    Script::Dives_Akuru,
    Script::Dogra,
    Script::Duployan,
    Script::Egyptian_Hieroglyphs,
    Script::Elymaic,
    Script::Grantha,
    Script::Gujarati,
    Script::Gunjala_Gondi,
    Script::Gurmukhi,
    Script::Hanifi_Rohingya,
    Script::Hanunoo,
    Script::Javanese,
    Script::Kaithi,
    Script::Kannada,
    Script::Kayah_Li,
    Script::Kharoshthi,
    Script::Khmer,
    Script::Khojki,
    Script::Khudawadi,
    Script::Lao,
    Script::Lepcha,
    Script::Limbu,
    Script::Mahajani,
    Script::Makasar,
    Script::Malayalam,
    Script::Mandaic,
    Script::Manichaean,
    Script::Marchen,
    Script::Masaram_Gondi,
    Script::Medefaidrin,
    Script::Meetei_Mayek,
    Script::Miao,
    Script::Modi,
    Script::Mongolian,
    Script::Multani,
    Script::Myanmar,
    Script::Newa,
    Script::Nko,
    Script::Old_Sogdian,
    Script::Old_Uyghur,
    Script::Oriya,
    Script::Pahawh_Hmong,
    Script::Phags_Pa,
    Script::Psalter_Pahlavi,
    Script::Rejang,
    Script::Saurashtra,
    Script::Sharada,
    Script::Siddham,
    Script::Sinhala,
    Script::Sogdian,
    Script::Soyombo,
    Script::Sundanese,
    Script::Syloti_Nagri,
    Script::Syriac,
    Script::Tagalog,
    Script::Tagbanwa,
    Script::Tai_Le,
    Script::Tai_Tham,
    Script::Tai_Viet,
    Script::Takri,
    Script::Tamil,
    Script::Telugu,
    Script::Thai,
    Script::Tibetan,
    Script::Tifinagh,
    Script::Tirhuta,
    Script::Zanabazar_Square,
    Script::Beria_Erfe,
    Script::Cypro_Minoan,
    Script::Garay,
    Script::Gurung_Khema,
    Script::Kawi,
    Script::Khitan_Small_Script,
    Script::Kirat_Rai,
    Script::Nag_Mundari,
    Script::Nandinagari,
    Script::Nyiakeng_Puachue_Hmong,
    Script::Ol_Onal,
    Script::Sidetic,
    Script::Sunuwar,
    Script::Tai_Yo,
    Script::Tangsa,
    Script::Todhri,
    Script::Tolong_Siki,
    Script::Toto,
    Script::Tulu_Tigalari,
    Script::Vithkuqi,
    Script::Wancho,
    Script::Yezidi,
];

/// The scripts of [`SHAPED_SCRIPTS`] whose letters are written joined, so
/// that letter spacing does not go between them (CSS Text Module Level 3,
/// 8.2.2).
const CURSIVE_SCRIPTS: &[Script] = &[
    Script::Adlam,
    Script::Arabic,
    Script::Chorasmian,
    Script::Hanifi_Rohingya,
    Script::Mandaic,
    Script::Manichaean,
    Script::Mongolian,
    Script::Nko,
    Script::Old_Uyghur,
    Script::Phags_Pa,
    Script::Psalter_Pahlavi,
    Script::Sogdian,
    Script::Syriac,
];

/// The scripts whose syllables are reordered, or stacked into conjuncts, by
/// a font's glyph substitutions: those of HarfBuzz's Indic, Khmer and
/// Myanmar shapers and the other Brahmic scripts of running text.
const SYLLABIC_SCRIPTS: &[Script] = &[
    Script::Balinese,
    Script::Bengali,
    Script::Devanagari,
    Script::Gujarati,
    Script::Gurmukhi,
    Script::Javanese,
    Script::Kannada,
    Script::Khmer,
    Script::Malayalam,
    Script::Myanmar,
    Script::Oriya,
    Script::Sinhala,
    Script::Sundanese,
    Script::Tai_Tham,
    Script::Tamil,
    Script::Telugu,
    Script::Tibetan,
];

/// The join controls (Unicode 16.0, 23.2): they tell a shaper how to join
/// and are not drawn, so a face need not have a glyph for them.
pub(super) const JOIN_CONTROLS: [char; 2] = ['\u{200C}', '\u{200D}'];

/// The Arabic Presentation Forms: letters already in their joined shapes.
const PRESENTATION_FORMS: [std::ops::RangeInclusive<char>; 2] =
    ['\u{FB50}'..='\u{FDFF}', '\u{FE70}'..='\u{FEFF}'];

/// The conjoining jamo of Hangul (Unicode 16.0, 3.12), which compose into
/// syllable blocks.
const CONJOINING_JAMO: [std::ops::RangeInclusive<char>; 3] = [
    '\u{1100}'..='\u{11FF}',
    '\u{A960}'..='\u{A97F}',
    '\u{D7B0}'..='\u{D7FF}',
];

/// A letter of a script whose text a glyph for each character does not
/// show.
fn of_shaped_script(c: char) -> bool {
    c.is_alphabetic()
        && SHAPED_SCRIPTS.contains(&c.script())
        && !PRESENTATION_FORMS.iter().any(|range| range.contains(&c))
}

/// Whether `text` cannot be shown with one glyph for each character: it has
/// a letter of a shaped script, a combining mark, a conjoining jamo or a
/// join control.
pub(super) fn needs_shaping(text: &str) -> bool {
    text.chars().any(|c| {
        is_combining_mark(c)
            || of_shaped_script(c)
            || JOIN_CONTROLS.contains(&c)
            || CONJOINING_JAMO.iter().any(|range| range.contains(&c))
    })
}

/// The scripts of `text` that only a face with glyph substitutions for them
/// shows, each with the first of its letters: without them letters are not
/// joined, or syllables are not formed. Thai and Lao are written in the
/// order their characters come in and need none.
pub(super) fn scripts_needing_rules(text: &str) -> Vec<(Script, char)> {
    let mut found: Vec<(Script, char)> = Vec::new();
    for c in text.chars().filter(|&c| of_shaped_script(c)) {
        let script = c.script();
        if (CURSIVE_SCRIPTS.contains(&script) || SYLLABIC_SCRIPTS.contains(&script))
            && !found.iter().any(|(seen, _)| *seen == script)
        {
            found.push((script, c));
        }
    }
    found
}

/// The script of each character of `text`, a character of no script of its
/// own (Common, Inherited) taking the one before it, or, at the start, the
/// first that follows (UAX #24, 5.1 and 5.2).
fn scripts_of(text: &str) -> Vec<(usize, Script)> {
    let own = |c: char| {
        let script = c.script();
        (!matches!(script, Script::Common | Script::Inherited | Script::Unknown)).then_some(script)
    };
    let mut current = text.chars().find_map(own).unwrap_or(Script::Common);
    text.char_indices()
        .map(|(at, c)| {
            current = own(c).unwrap_or(current);
            (at, current)
        })
        .collect()
}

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
    /// in a right-to-left run and has no exact mirror image.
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

        // The runs of one level and one script, in logical order.
        let mut runs: Vec<(Range<usize>, Level, Script)> = Vec::new();
        for (at, script) in scripts_of(line) {
            let level = levels[range.start + at];
            let end = at + line[at..].chars().next().map_or(0, char::len_utf8);
            match runs.last_mut() {
                Some((run, l, s)) if *l == level && *s == script => run.end = end,
                _ => runs.push((at..end, level, script)),
            }
        }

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
        let glyphs = self
            .shaper
            .shape(run, right_to_left, script, self.spacing == 0.0)?;
        let mut starts: Vec<usize> = glyphs.iter().map(|glyph| glyph.cluster).collect();
        starts.sort_unstable();
        starts.dedup();
        let cursive = CURSIVE_SCRIPTS.contains(&script);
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn text_drawn_a_glyph_for_each_character_needs_no_shaping() {
        for text in [
            "Hello, world (1)",
            "\u{e9}\u{3b1}\u{436}",
            "\u{65e5}\u{672c}\u{d55c}",
            "\u{5e9}\u{5dc}\u{5d5}\u{5dd}",
            // Arabic digits, an Arabic comma, a presentation form.
            "\u{661}\u{662}\u{60c}\u{fe8d}",
            // Devanagari digits.
            "\u{967}\u{968}",
        ] {
            assert!(!needs_shaping(text), "{text}");
        }
    }

    #[test]
    fn joined_reordered_marked_and_composed_text_needs_shaping() {
        for text in [
            "\u{633}\u{644}\u{627}\u{645}",
            "\u{915}\u{93f}",
            "e\u{301}",
            "\u{5e9}\u{5b8}",
            "\u{e01}\u{e32}",
            "\u{1112}\u{1161}\u{11ab}",
            "a\u{200c}b",
        ] {
            assert!(needs_shaping(text), "{text}");
        }
    }

    #[test]
    fn a_face_needs_rules_for_the_scripts_that_join_or_reorder() {
        assert_eq!(
            scripts_needing_rules("a \u{628}\u{628} \u{915} \u{e01} e\u{301}"),
            [(Script::Arabic, '\u{628}'), (Script::Devanagari, '\u{915}')]
        );
    }

    #[test]
    fn a_character_of_no_script_takes_its_neighbours() {
        let scripts: Vec<Script> = scripts_of("(ab \u{915}1")
            .into_iter()
            .map(|(_, script)| script)
            .collect();
        assert_eq!(
            scripts,
            [
                Script::Latin,
                Script::Latin,
                Script::Latin,
                Script::Latin,
                Script::Devanagari,
                Script::Devanagari,
            ]
        );
    }
}
