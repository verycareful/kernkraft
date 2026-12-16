// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Which code of the page's font shows a character of the new text. A font
//! may give one character by several codes, each a glyph of its own (the
//! sizes of a TeX bracket, the angles of an arrow tip), so a character the
//! block keeps is shown by the code that showed it. Which characters are
//! kept is a longest common subsequence of the old text and the new, found
//! in linear space (Hirschberg, CACM 18(6), 1975).

/// A character of the block being edited, as the page showed it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Original {
    /// The character as the block reads.
    pub typed: char,
    /// The code that showed it, when that is a code of the font the new text
    /// follows and stands for one character.
    pub code: Option<Code>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Code {
    pub code: u8,
    /// The character the font says the code is. It differs from
    /// [`Original::typed`] under an `ActualText`, as for a mirrored bracket.
    pub drawn: char,
}

/// For each character of `new`, the index of the character of `old` it
/// keeps, along a longest common subsequence.
pub(super) fn matches(old: &[char], new: &[char]) -> Vec<Option<usize>> {
    let mut kept = vec![None; new.len()];
    // What both texts start and end with is in a longest common
    // subsequence, and an edit leaves most of a block so.
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    for (index, slot) in kept.iter_mut().take(head).enumerate() {
        *slot = Some(index);
    }
    for back in 1..=tail {
        kept[new.len() - back] = Some(old.len() - back);
    }
    align(
        &old[head..old.len() - tail],
        &new[head..new.len() - tail],
        head,
        &mut kept[head..new.len() - tail],
    );
    kept
}

/// Fills `kept`, one slot for each character of `new`; `old_at` is the index
/// of `old`'s first character in the whole old text.
fn align(old: &[char], new: &[char], old_at: usize, kept: &mut [Option<usize>]) {
    if old.is_empty() || new.is_empty() {
        return;
    }
    if let [only] = old {
        if let Some(at) = new.iter().position(|c| c == only) {
            kept[at] = Some(old_at);
        }
        return;
    }
    let middle = old.len() / 2;
    let before = lengths(old[..middle].iter(), new.iter());
    let after = lengths(old[middle..].iter().rev(), new.iter().rev());
    let split = (0..=new.len())
        .max_by_key(|&at| before[at] + after[new.len() - at])
        .unwrap_or(0);
    let (kept_before, kept_after) = kept.split_at_mut(split);
    align(&old[..middle], &new[..split], old_at, kept_before);
    align(&old[middle..], &new[split..], old_at + middle, kept_after);
}

/// The length of a longest common subsequence of `old` and each prefix of
/// `new`, by the prefix's length.
fn lengths<'a>(
    old: impl Iterator<Item = &'a char>,
    new: impl Iterator<Item = &'a char> + Clone,
) -> Vec<usize> {
    let mut row = vec![0; new.clone().count() + 1];
    for a in old {
        let mut diagonal = 0;
        for (at, b) in new.clone().enumerate() {
            let above = row[at + 1];
            row[at + 1] = if a == b {
                diagonal + 1
            } else {
                above.max(row[at])
            };
            diagonal = above;
        }
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every text of up to `longest` characters of `ab(`.
    fn texts(longest: usize) -> Vec<Vec<char>> {
        let mut all = vec![Vec::new()];
        let mut last = all.clone();
        for _ in 0..longest {
            last = last
                .iter()
                .flat_map(|text| ['a', 'b', '('].map(|c| text.iter().copied().chain([c]).collect()))
                .collect();
            all.extend(last.clone());
        }
        all
    }

    /// The length by the definition: the first characters are matched, or
    /// one of them is not in the subsequence.
    fn longest(old: &[char], new: &[char]) -> usize {
        match (old.split_first(), new.split_first()) {
            (Some((a, old_rest)), Some((b, new_rest))) => {
                let skipped = longest(old_rest, new).max(longest(old, new_rest));
                if a == b {
                    skipped.max(1 + longest(old_rest, new_rest))
                } else {
                    skipped
                }
            }
            _ => 0,
        }
    }

    #[test]
    fn the_matches_are_a_longest_common_subsequence() {
        for old in texts(4) {
            for new in texts(4) {
                let kept = matches(&old, &new);
                assert_eq!(kept.len(), new.len());
                let pairs: Vec<(usize, usize)> = kept
                    .iter()
                    .enumerate()
                    .filter_map(|(at, from)| from.map(|from| (from, at)))
                    .collect();
                assert!(
                    pairs.iter().all(|&(from, at)| old[from] == new[at]),
                    "{old:?} {new:?}"
                );
                assert!(
                    pairs.windows(2).all(|pair| pair[0].0 < pair[1].0),
                    "{old:?} {new:?}"
                );
                assert_eq!(pairs.len(), longest(&old, &new), "{old:?} {new:?}");
            }
        }
    }
}
