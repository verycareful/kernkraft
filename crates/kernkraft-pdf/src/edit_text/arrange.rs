// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Setting a line of new text in the order it is shown in: Unicode Standard
//! Annex #9 (UAX #9), P2 and P3 (the level of a paragraph), W1 to W7, N0 to
//! N2 and I1 to I2 (the level of a character), L1 and L2 (the order of a
//! line) and L4 (mirroring), with the pairs of BidiMirroring.txt.
//!
//! This is the setting of text in the page's own font, a code for each
//! character; an embedded face's text is shaped ([`super::shaping`]).
//!
//! The text of an edit is in logical order, the order it was typed in. A
//! line is broken in that order ([`super::typeset`]), and each broken line
//! is then shown in the order its levels give. The glyphs are not written
//! in that order, though: they are written in logical order, each piece
//! placed where it stands, which is how Cairo writes a page and what lets
//! [`crate::text`] read a line back in its own order from the order its
//! glyphs were drawn in. A piece is a run of characters that stand side by
//! side in the order they were typed in, so a line of left-to-right text is
//! one piece, and a right-to-left word is a piece for each letter.
//!
//! A character that is drawn mirrored where its level is odd (a bracket) is
//! a piece of its own: the glyph of the character that is its mirror image,
//! with the character typed as its `ActualText` (ISO 32000-1, 14.9.4), as
//! Cairo writes it. Where BidiMirroring.txt marks the pair as a best fit the
//! image is only approximate, and the edit's answer names the character
//! ([`approximated`]). One with no mirror image at all is
//! [`PdfError::MirroredGlyphNotSet`].

use std::ops::Range;

use unicode_bidi::{BidiInfo, Level};

use super::mirrored_table::{BEST_FIT_PAIRS, BIDI_MIRRORED, MIRROR_PAIRS};
use super::typeset::{self, Advance, Set};
use crate::PdfError;

/// A run of characters shown side by side in the order they were typed in.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Piece {
    /// The characters whose glyphs are drawn.
    pub text: String,
    /// The byte of [`Set::text`] the piece's first character was typed at.
    pub at: usize,
    /// What the glyphs stand for when it is not `text`: the character typed
    /// where `text` is its mirror image.
    pub actual: Option<String>,
    /// The distance from the left edge of the line to the piece's left
    /// edge, in text space units.
    pub left: f64,
}

/// A line as it is shown.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Arranged {
    /// The pieces in the order the characters were typed in.
    pub pieces: Vec<Piece>,
    /// The width of the line, in text space units.
    pub width: f64,
    /// Whether the line's paragraph is right to left, so that the line is
    /// set against the right edge of the block.
    pub right_to_left: bool,
}

/// Whether `c` is drawn mirrored where its direction is right to left: it
/// has the Bidi_Mirrored property.
pub(super) fn is_mirrored(c: char) -> bool {
    let code = u32::from(c);
    BIDI_MIRRORED
        .binary_search_by(|&(first, last)| {
            if code < first {
                std::cmp::Ordering::Greater
            } else if code > last {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// The character whose glyph is drawn for a mirrored one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Mirror {
    pub image: char,
    /// Whether the glyph is only approximately the mirror image.
    pub best_fit: bool,
}

/// The character whose glyph is the mirror image of `c`'s, exactly or as the
/// best fit, when there is one.
pub(super) fn mirror_of(c: char) -> Option<Mirror> {
    let code = u32::from(c);
    [(MIRROR_PAIRS, false), (BEST_FIT_PAIRS, true)]
        .into_iter()
        .find_map(|(pairs, best_fit)| {
            let at = pairs
                .binary_search_by_key(&code, |&(first, _)| first)
                .ok()?;
            let image = char::from_u32(pairs[at].1)?;
            Some(Mirror { image, best_fit })
        })
}

/// The characters of `text` that are drawn with an approximate mirror image:
/// those with only a best fit that stand in a right-to-left run, each once,
/// in the order typed.
pub(super) fn approximated(text: &str) -> Vec<char> {
    let info = BidiInfo::new(text, None);
    let mut found = Vec::new();
    for (at, c) in text.char_indices() {
        if info.levels[at].is_rtl()
            && mirror_of(c).is_some_and(|mirror| mirror.best_fit)
            && !found.contains(&c)
        {
            found.push(c);
        }
    }
    found
}

/// The drawn characters of `text` and, after them, the mirror images a font
/// must have for `text` to be set: the exact one of each character that has
/// one, whatever the direction of its run, and the best fit of each
/// [`approximated`] one.
pub(super) fn with_mirror_images(text: &str) -> String {
    let mut all = typeset::shown(text);
    let exact: Vec<char> = all
        .chars()
        .filter_map(mirror_of)
        .filter(|mirror| !mirror.best_fit)
        .map(|mirror| mirror.image)
        .collect();
    all.extend(exact);
    all.extend(
        approximated(text)
            .into_iter()
            .filter_map(mirror_of)
            .map(|mirror| mirror.image),
    );
    all
}

/// The pieces of the line of `set` that is `range` of `set.text`, in the
/// paragraph `levels` and `info` give.
fn pieces_of(
    info: &BidiInfo<'_>,
    paragraph: &unicode_bidi::ParagraphInfo,
    text: &str,
    range: Range<usize>,
    advance: &Advance<'_>,
) -> Result<(Vec<Piece>, f64), PdfError> {
    let levels = info.reordered_levels(paragraph, range.clone());
    // What is drawn for each character, in logical order: the character, or
    // its mirror image where it is mirrored.
    let mut drawn: Vec<(char, Option<char>, Level, usize)> = Vec::new();
    for (offset, c) in text.char_indices() {
        let level = levels[range.start + offset];
        if level.is_rtl() && is_mirrored(c) {
            let Some(mirror) = mirror_of(c) else {
                return Err(PdfError::MirroredGlyphNotSet { character: c });
            };
            drawn.push((mirror.image, Some(c), level, range.start + offset));
        } else {
            drawn.push((c, None, level, range.start + offset));
        }
    }
    let level_list: Vec<Level> = drawn.iter().map(|&(_, _, level, _)| level).collect();
    // `visual_to_logical[place]` is the character shown at `place`.
    let visual_to_logical = BidiInfo::reorder_visual(&level_list);
    let mut place_of = vec![0usize; drawn.len()];
    let mut left_of = vec![0.0f64; drawn.len()];
    let mut width = 0.0;
    for (place, &logical) in visual_to_logical.iter().enumerate() {
        place_of[logical] = place;
        left_of[logical] = width;
        width += advance(drawn[logical].3, drawn[logical].0)?;
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for (logical, &(c, typed, _, at)) in drawn.iter().enumerate() {
        let continues = logical > 0 && place_of[logical] == place_of[logical - 1] + 1;
        match pieces.last_mut() {
            Some(piece) if continues && typed.is_none() && piece.actual.is_none() => {
                piece.text.push(c);
            }
            _ => pieces.push(Piece {
                text: c.to_string(),
                at,
                actual: typed.map(String::from),
                left: left_of[logical],
            }),
        }
    }
    Ok((pieces, width))
}

/// The lines of `set`, each as it is shown. A paragraph's level is its
/// first strong character's (P2, P3).
///
/// [`PdfError::MirroredGlyphNotSet`] for a character that is mirrored in a
/// right-to-left run.
pub(super) fn arrange(set: &Set, advance: &Advance<'_>) -> Result<Vec<Arranged>, PdfError> {
    let info = BidiInfo::new(&set.text, None);
    let mut arranged = Vec::with_capacity(set.lines.len());
    for line in &set.lines {
        let paragraph = info
            .paragraphs
            .iter()
            .rfind(|paragraph| paragraph.range.start <= line.range.start);
        let (pieces, width, right_to_left) = match paragraph {
            Some(paragraph) if info.has_rtl() => {
                let (pieces, width) =
                    pieces_of(&info, paragraph, &line.text, line.range.clone(), advance)?;
                (pieces, width, paragraph.level.is_rtl())
            }
            _ => {
                let width = line
                    .text
                    .char_indices()
                    .map(|(at, c)| advance(line.range.start + at, c))
                    .sum::<Result<f64, _>>()?;
                let pieces = vec![Piece {
                    text: line.text.clone(),
                    at: line.range.start,
                    actual: None,
                    left: 0.0,
                }];
                (pieces, width, false)
            }
        };
        arranged.push(Arranged {
            pieces,
            width,
            right_to_left,
        });
    }
    Ok(arranged)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::edit_text::typeset::lines;

    const SHIN: &str = "\u{05e9}";
    const LAMED: &str = "\u{05dc}";
    const VAV: &str = "\u{05d5}";
    const FINAL_MEM: &str = "\u{05dd}";

    /// Every character one unit wide.
    fn unit(_: usize, _: char) -> Result<f64, PdfError> {
        Ok(1.0)
    }

    fn counted(_: usize, text: &str) -> Result<f64, PdfError> {
        Ok(text.chars().count() as f64)
    }

    fn arranged(text: &str, width: f64) -> Vec<Arranged> {
        arrange(&lines(text, width, &counted).unwrap(), &unit).unwrap()
    }

    fn pieces(line: &Arranged) -> Vec<(&str, f64)> {
        line.pieces
            .iter()
            .map(|piece| (piece.text.as_str(), piece.left))
            .collect()
    }

    #[test]
    fn a_line_of_latin_is_one_piece_at_the_left() {
        let all = arranged("abc def", 99.0);
        assert_eq!(pieces(&all[0]), [("abc def", 0.0)]);
        assert_eq!(all[0].width, 7.0);
        assert!(!all[0].right_to_left);
    }

    #[test]
    fn a_hebrew_word_is_a_piece_for_each_letter_from_the_right() {
        // Shin lamed vav mem, typed in that order, is level 1 in a
        // paragraph that starts with a strong right-to-left character
        // (P2, P3), so the line is reversed: shin is the rightmost of four
        // places and mem the leftmost.
        let text = format!("{SHIN}{LAMED}{VAV}{FINAL_MEM}");
        let all = arranged(&text, 99.0);
        assert_eq!(
            pieces(&all[0]),
            [(SHIN, 3.0), (LAMED, 2.0), (VAV, 1.0), (FINAL_MEM, 0.0)]
        );
        assert_eq!(all[0].width, 4.0);
        assert!(all[0].right_to_left);
    }

    #[test]
    fn a_hebrew_phrase_in_a_latin_line_keeps_the_latin_in_one_piece_each() {
        // `abc `, a word, ` def`: places 0 to 3 are `abc `, the word's
        // letters fill 4 to 7 reversed, and ` def` is 8 to 11 (levels 0, 1,
        // 0; the spaces take the paragraph's level, N2).
        let text = format!("abc {SHIN}{LAMED}{VAV}{FINAL_MEM} def");
        let all = arranged(&text, 99.0);
        assert_eq!(
            pieces(&all[0]),
            [
                ("abc ", 0.0),
                (SHIN, 7.0),
                (LAMED, 6.0),
                (VAV, 5.0),
                (FINAL_MEM, 4.0),
                (" def", 8.0)
            ]
        );
        assert!(!all[0].right_to_left);
    }

    #[test]
    fn digits_in_a_right_to_left_line_stay_side_by_side() {
        // Shalom, a space and `2026`: levels 1, 1, 2 (W, I2). The line
        // reads from the right: `2026` is at places 0 to 3 as one piece,
        // the space is at 4 and the word reversed at 5 to 8.
        let text = format!("{SHIN}{LAMED}{VAV}{FINAL_MEM} 2026");
        let all = arranged(&text, 99.0);
        assert_eq!(
            pieces(&all[0]),
            [
                (SHIN, 8.0),
                (LAMED, 7.0),
                (VAV, 6.0),
                (FINAL_MEM, 5.0),
                (" ", 4.0),
                ("2026", 0.0)
            ]
        );
    }

    #[test]
    fn each_wrapped_line_is_arranged_by_itself_in_its_paragraphs_level() {
        // Two Hebrew words that wrap: each line is its own width, both in
        // the right-to-left paragraph.
        let word = format!("{SHIN}{LAMED}{VAV}{FINAL_MEM}");
        let all = arranged(&format!("{word} {word}"), 4.0);
        assert_eq!(all.len(), 2);
        assert!(all
            .iter()
            .all(|line| line.right_to_left && line.width == 4.0));
    }

    #[test]
    fn a_bracket_in_a_right_to_left_run_is_its_mirror_image_with_the_text_typed() {
        // `(`, shin, lamed, `)` in a right-to-left paragraph: the brackets
        // pair around right-to-left letters, so all four are level 1 and
        // the line is reversed. The typed `(` is at the rightmost place,
        // drawn as the glyph of `)`, and the typed `)` at the leftmost,
        // drawn as the glyph of `(`.
        let text = format!("({SHIN}{LAMED})");
        let all = arranged(&text, 99.0);
        let pieces: Vec<(&str, Option<&str>, f64)> = all[0]
            .pieces
            .iter()
            .map(|piece| (piece.text.as_str(), piece.actual.as_deref(), piece.left))
            .collect();
        assert_eq!(
            pieces,
            [
                (")", Some("("), 3.0),
                (SHIN, None, 2.0),
                (LAMED, None, 1.0),
                ("(", Some(")"), 0.0)
            ]
        );
    }

    #[test]
    fn a_mirrored_character_with_only_a_best_fit_image_is_drawn_as_that_image() {
        // BidiMirroring.txt gives U+2209 the best fit U+220C. After a
        // right-to-left letter it is level 1, at the leftmost of two places.
        let all = arranged(&format!("{SHIN}\u{2209}"), 99.0);
        let pieces: Vec<(&str, Option<&str>, f64)> = all[0]
            .pieces
            .iter()
            .map(|piece| (piece.text.as_str(), piece.actual.as_deref(), piece.left))
            .collect();
        assert_eq!(
            pieces,
            [(SHIN, None, 1.0), ("\u{220c}", Some("\u{2209}"), 0.0)]
        );
    }

    #[test]
    fn a_mirrored_character_with_no_image_is_refused() {
        // U+2140 has Bidi_Mirrored and no Bidi_Mirroring_Glyph.
        let text = format!("{SHIN}\u{2140}");
        let set = lines(&text, 99.0, &counted).unwrap();
        assert!(matches!(
            arrange(&set, &unit),
            Err(PdfError::MirroredGlyphNotSet {
                character: '\u{2140}'
            })
        ));
    }

    #[test]
    fn a_mirror_image_says_whether_it_is_exact() {
        let exact = |image| {
            Some(Mirror {
                image,
                best_fit: false,
            })
        };
        assert_eq!(mirror_of('('), exact(')'));
        assert_eq!(mirror_of(']'), exact('['));
        assert_eq!(
            mirror_of('\u{2209}'),
            Some(Mirror {
                image: '\u{220c}',
                best_fit: true
            })
        );
        assert_eq!(mirror_of('a'), None);
        assert_eq!(mirror_of('\u{2140}'), None);
    }

    #[test]
    fn the_approximated_characters_are_the_best_fits_drawn_right_to_left_once_each() {
        // After a right-to-left letter every neutral is level 1. The bracket
        // has an exact image and U+2140 none, so neither is approximated.
        let text = format!("{SHIN} \u{220c} \u{2209} \u{220c} ( \u{2140}");
        assert_eq!(approximated(&text), ['\u{220c}', '\u{2209}']);
        assert!(approximated("abc \u{2209}").is_empty());
        // A hard break ends the paragraph: the second is left to right.
        assert!(approximated(&format!("{SHIN}\nabc \u{2209}")).is_empty());
    }

    #[test]
    fn a_face_needs_the_image_of_a_best_fit_only_where_it_is_right_to_left() {
        assert_eq!(with_mirror_images("(a\n"), "(a)");
        assert_eq!(with_mirror_images("a\u{2209}"), "a\u{2209}");
        assert_eq!(
            with_mirror_images(&format!("{SHIN}\u{2209}")),
            format!("{SHIN}\u{2209}\u{220c}")
        );
    }

    #[test]
    fn a_bracket_in_a_left_to_right_run_is_set() {
        let all = arranged("(abc)", 99.0);
        assert_eq!(pieces(&all[0]), [("(abc)", 0.0)]);
    }

    #[test]
    fn the_table_has_the_brackets_and_not_the_letters() {
        for c in [
            '(', ')', '[', ']', '{', '}', '<', '>', '\u{00ab}', '\u{00bb}',
        ] {
            assert!(is_mirrored(c), "{c}");
        }
        for c in ['a', '1', ' ', '\u{05d0}'] {
            assert!(!is_mirrored(c), "{c}");
        }
    }
}
