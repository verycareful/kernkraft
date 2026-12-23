// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The stretches of a text that are read as one character: a face sets the
//! whole of one, and the caret steps over it. These are the rules of UAX #29
//! for combining and spacing marks, joiners, selectors, flags, Hangul
//! syllables and the conjuncts of Indic scripts.

use std::ops::Range;

use unicode_normalization::char::is_combining_mark;

const ZERO_WIDTH_JOINER: char = '\u{200D}';

pub(crate) fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | ZERO_WIDTH_JOINER)
}

/// Variation selectors (Unicode 16.0, 23.4), their supplement, and the emoji
/// skin tone modifiers.
pub(crate) fn is_selector(c: char) -> bool {
    matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}' | '\u{1F3FB}'..='\u{1F3FF}')
}

/// Marks that follow their letter and are not of a mark category (GB9a), and
/// the tag characters of flags (GB9).
fn is_extension(c: char) -> bool {
    matches!(c, '\u{E33}' | '\u{EB3}' | '\u{E0020}'..='\u{E007F}')
}

/// The viramas that join the consonants around them into one conjunct
/// (`Indic_Conjunct_Break=Linker`, UAX #29, GB9c).
fn is_linker(c: char) -> bool {
    matches!(
        c,
        '\u{94D}' | '\u{9CD}' | '\u{ACD}' | '\u{B4D}' | '\u{C4D}' | '\u{D4D}'
    )
}

fn is_regional_indicator(c: char) -> bool {
    matches!(c, '\u{1F1E6}'..='\u{1F1FF}')
}

/// The kinds of Hangul jamo and syllable (UAX #29, `Hangul_Syllable_Type`).
#[derive(Clone, Copy, PartialEq)]
enum Jamo {
    Leading,
    Vowel,
    Trailing,
    OpenSyllable,
    ClosedSyllable,
}

/// The first precomposed syllable, the last, and how many share a leading
/// consonant and vowel (Unicode 16.0, 3.12).
const SYLLABLE_FIRST: u32 = 0xAC00;
const SYLLABLE_LAST: u32 = 0xD7A3;
const TRAILING_COUNT: u32 = 28;

fn jamo(c: char) -> Option<Jamo> {
    Some(match u32::from(c) {
        0x1100..=0x115F | 0xA960..=0xA97C => Jamo::Leading,
        0x1160..=0x11A7 | 0xD7B0..=0xD7C6 => Jamo::Vowel,
        0x11A8..=0x11FF | 0xD7CB..=0xD7FB => Jamo::Trailing,
        code @ SYLLABLE_FIRST..=SYLLABLE_LAST => {
            if (code - SYLLABLE_FIRST).is_multiple_of(TRAILING_COUNT) {
                Jamo::OpenSyllable
            } else {
                Jamo::ClosedSyllable
            }
        }
        _ => return None,
    })
}

/// UAX #29, GB6 to GB8.
fn one_syllable(before: char, after: char) -> bool {
    use Jamo::{ClosedSyllable, Leading, OpenSyllable, Trailing, Vowel};
    matches!(
        (jamo(before), jamo(after)),
        (
            Some(Leading),
            Some(Leading | Vowel | OpenSyllable | ClosedSyllable)
        ) | (Some(OpenSyllable | Vowel), Some(Vowel | Trailing))
            | (Some(ClosedSyllable | Trailing), Some(Trailing))
    )
}

/// The clusters of `text`, in order.
pub(crate) fn clusters(text: &str) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut before = None;
    let mut joined = false;
    let mut linked = false;
    let mut indicators = 0;
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        let mark = is_joiner(c) || is_selector(c) || is_extension(c) || is_combining_mark(c);
        let flag = is_regional_indicator(c) && indicators % 2 == 1;
        let belongs = mark
            || joined
            || flag
            || (linked && c.is_alphabetic())
            || (c == '\n' && before == Some('\r'))
            || before.is_some_and(|b| one_syllable(b, c));
        indicators = if is_regional_indicator(c) {
            indicators + 1
        } else {
            0
        };
        // A joiner after a virama keeps the conjunct open.
        linked = is_linker(c) || (linked && is_joiner(c));
        joined = c == ZERO_WIDTH_JOINER;
        before = Some(c);
        match ranges.last_mut() {
            Some(last) if belongs => last.end = end,
            _ => ranges.push(at..end),
        }
    }
    ranges
}
