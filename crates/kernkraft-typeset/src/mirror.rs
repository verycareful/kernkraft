// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Mirroring (UAX #9, rule L4): which characters are drawn mirrored in a
//! right-to-left run, and the character whose glyph is their mirror image
//! (BidiMirroring.txt).

use crate::mirrored_table::{BEST_FIT_PAIRS, BIDI_MIRRORED, MIRROR_PAIRS};

/// Whether `c` is drawn mirrored where its direction is right to left: it
/// has the Bidi_Mirrored property.
pub fn is_mirrored(c: char) -> bool {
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
pub struct Mirror {
    pub image: char,
    /// Whether the glyph is only approximately the mirror image.
    pub best_fit: bool,
}

/// The character whose glyph is the mirror image of `c`'s, exactly or as the
/// best fit, when there is one.
pub fn mirror_of(c: char) -> Option<Mirror> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
