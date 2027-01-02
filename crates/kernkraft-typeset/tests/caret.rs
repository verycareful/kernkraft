// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The caret, hits and selections. Clusters are those of UAX #29, and the
//! order of mixed text that of UAX #9.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod text;

use kernkraft_typeset::caret::{Affinity, Move, Position};
use kernkraft_typeset::line::TextLayout;
use text::{close, plain, set, width_of, WIDE};

use Affinity::{Downstream, Upstream};

fn at(offset: usize) -> Position {
    Position {
        paragraph: 0,
        offset,
    }
}

fn layout(text: &str) -> TextLayout {
    set(&[plain(text)], WIDE)
}

fn x(set: &TextLayout, offset: usize, affinity: Affinity) -> f64 {
    set.caret(at(offset), affinity).unwrap().top.0
}

/// Every offset the caret visits going forward from the start.
fn visited(set: &TextLayout) -> Vec<usize> {
    let mut position = at(0);
    let mut found = Vec::new();
    loop {
        let (next, _) = set.next(position, Downstream, Move::ClusterForward);
        if next == position {
            return found;
        }
        found.push(next.offset);
        position = next;
    }
}

#[test]
fn caret_steps_by_grapheme() {
    for (text, stops) in [
        // A man, a woman and a girl joined into one family.
        (
            "a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}b",
            vec![1, 19, 20],
        ),
        // Tamil ta, mi, and zha with its pulli.
        ("\u{BA4}\u{BAE}\u{BBF}\u{BB4}\u{BCD}", vec![3, 9, 15]),
        // Hindi na, ma, and the conjunct ste.
        ("\u{928}\u{92E}\u{938}\u{94D}\u{924}\u{947}", vec![3, 6, 18]),
        // Two flags and a Hangul syllable made of jamo.
        ("\u{1F1EE}\u{1F1F3}\u{1F1EB}\u{1F1F7}", vec![8, 16]),
        ("\u{1112}\u{1161}\u{11AB}a", vec![9, 10]),
    ] {
        let set = layout(text);
        assert_eq!(visited(&set), stops, "{text}");
        let mut before = x(&set, 0, Downstream);
        for offset in stops {
            let here = x(&set, offset, Downstream);
            assert!(here > before, "{text} {offset}");
            before = here;
        }
    }
}

#[test]
fn caret_at_a_direction_change_has_two_places() {
    let set = layout("abc \u{5D0}\u{5D1}\u{5D2}");
    // After the space: at the end of the Latin text, or before the first
    // Hebrew letter, which is at the far right.
    close(x(&set, 4, Upstream), leading("abc "));
    close(x(&set, 4, Downstream), set.lines[0].rect.width);
    close(x(&set, 10, Downstream), leading("abc "));
}

#[test]
fn up_and_down_keep_the_column() {
    let set = layout("abcdef\u{b}iiiiiiiiiiiiiiiiii\u{b}abcdef");
    let column = set.column(at(3), Downstream).unwrap();
    let (down, affinity) = set.next(at(3), Downstream, Move::LineDown { x: column });
    assert_eq!(set.lines[1].range.start, 7);
    assert!((x(&set, down.offset, affinity) - column).abs() < width_of("i"));
    let (third, affinity) = set.next(down, affinity, Move::LineDown { x: column });
    assert_eq!(third, at(set.lines[2].range.start + 3));
    let (up, affinity) = set.next(third, affinity, Move::LineUp { x: column });
    let (up, _) = set.next(up, affinity, Move::LineUp { x: column });
    assert_eq!(up, at(3));
    // There is nowhere to go from the first and last lines.
    assert_eq!(
        set.next(at(3), Downstream, Move::LineUp { x: column }).0,
        at(3)
    );
}

#[test]
fn lines_and_words() {
    let text = "one two, three\u{b}four";
    let set = layout(text);
    let go = |offset, movement| set.next(at(offset), Downstream, movement).0.offset;
    assert_eq!(go(5, Move::LineStart), 0);
    assert_eq!(go(5, Move::LineEnd), 14);
    assert_eq!(go(0, Move::WordForward), 4);
    assert_eq!(go(4, Move::WordForward), 7);
    assert_eq!(go(7, Move::WordForward), 9);
    assert_eq!(go(9, Move::WordBack), 7);
    assert_eq!(go(17, Move::WordForward), text.len());
    // The caret crosses into the next paragraph and back.
    let two = set_two();
    let (next, _) = two.next(at(2), Downstream, Move::ClusterForward);
    assert_eq!(
        next,
        Position {
            paragraph: 1,
            offset: 0
        }
    );
    assert_eq!(two.next(next, Downstream, Move::ClusterBack).0, at(2));
}

fn set_two() -> TextLayout {
    set(&[plain("ab"), plain("cd")], WIDE)
}

#[test]
fn a_wrapped_line_has_two_places_at_its_end() {
    let text = "aaaa bbbb";
    let set = set(&[plain(text)], width_of("aaaa") + 1.0);
    let end = set.caret(at(5), Upstream).unwrap();
    let start = set.caret(at(5), Downstream).unwrap();
    close(start.top.0, 0.0);
    close(end.top.0, leading("aaaa "));
    assert!(start.top.1 > end.top.1);
}

#[test]
fn hit_outside_goes_to_the_nearest_line() {
    let set = layout("abc\u{b}def");
    let hit = |x, y| set.hit(x, y).unwrap().0.offset;
    assert_eq!(hit(0.0, -100.0), 0);
    assert_eq!(hit(1e6, -100.0), 3);
    assert_eq!(hit(-50.0, 1000.0), 4);
    assert_eq!(hit(1e6, 1000.0), 7);
    // The nearer side of a letter.
    let b = width_of("a");
    assert_eq!(hit(b + 0.1, 5.0), 1);
    assert_eq!(hit(width_of("ab") - 0.1, 5.0), 2);
}

#[test]
fn selection_in_mixed_text_is_several_boxes() {
    let set = layout("abc \u{5D0}\u{5D1}\u{5D2} def");
    // From the c to the first Hebrew letter, which stands at the right end of
    // its word.
    let quads = set.selection(at(6), at(2));
    assert_eq!(quads.len(), 2);
    close(quads[0].0[0].0, width_of("ab"));
    close(quads[0].0[1].0, leading("abc "));
    assert!(quads[1].0[0].0 > quads[0].0[1].0);
    assert_eq!(set.selection(at(0), at(3)).len(), 1);
    assert!(set.selection(at(2), at(2)).is_empty());
}

#[test]
fn a_required_ligature_is_parted_evenly_and_a_missing_place_is_none() {
    let set = layout("\u{644}\u{627}");
    assert_eq!(visited(&set), [2, 4]);
    let width = set.lines[0].rect.width;
    close(x(&set, 0, Downstream), width);
    close(x(&set, 2, Downstream), width / 2.0);
    assert!(set.caret(at(1), Downstream).is_none());
    assert!(set.caret(at(99), Downstream).is_none());
}

/// How far `text` reaches when something follows it, so that its last space
/// does not hang.
fn leading(text: &str) -> f64 {
    width_of(&format!("{text}.")) - width_of(".")
}

/// A prepended mark belongs to what follows it (UAX #29, GB9b), and a full
/// stop between digits does not end a word (WB11, WB12).
#[test]
fn characters_and_words_are_those_of_uax29() {
    assert_eq!(visited(&layout("\u{600}1a")), [3, 4]);
    let set = layout("pay 3.50 now");
    let go = |offset| set.next(at(offset), Downstream, Move::WordForward).0.offset;
    assert_eq!(go(0), 4);
    assert_eq!(go(4), 9);
    assert_eq!(set.next(at(9), Downstream, Move::WordBack).0.offset, 4);
}
