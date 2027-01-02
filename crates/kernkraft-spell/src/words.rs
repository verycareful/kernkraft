// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Which pieces of a text are words to check. Words are those of UAX #29;
//! addresses, paths, names of files and code, and anything with a digit are
//! left alone.

use std::borrow::Cow;
use std::ops::Range;

use unicode_normalization::{is_nfc, UnicodeNormalization};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) const CURLY_APOSTROPHE: char = '\u{2019}';
pub(crate) const CURLY_APOSTROPHE_STR: &str = "\u{2019}";
/// A hyphen that only shows where a line may break.
const SOFT_HYPHEN: char = '\u{ad}';
/// The hyphens that join the parts of a compound: hyphen-minus, hyphen and
/// the non-breaking hyphen.
const HYPHENS: [&str; 3] = ["-", "\u{2010}", "\u{2011}"];
/// The scripts written without spaces between words, which UAX #29 leaves to
/// a dictionary to divide: Thai, Lao, Myanmar, Khmer, Hiragana, Katakana and
/// the Han ideographs (their Unicode blocks).
const UNDIVIDED: [(char, char); 9] = [
    ('\u{e00}', '\u{eff}'),
    ('\u{1000}', '\u{109f}'),
    ('\u{1780}', '\u{17ff}'),
    ('\u{3040}', '\u{30ff}'),
    ('\u{31f0}', '\u{31ff}'),
    ('\u{3400}', '\u{4dbf}'),
    ('\u{4e00}', '\u{9fff}'),
    ('\u{f900}', '\u{faff}'),
    ('\u{20000}', '\u{3ffff}'),
];
/// What may stand before and after an address without being part of it.
const BEFORE: &[char] = &[
    '(', '[', '{', '<', '"', '\'', '\u{201c}', '\u{2018}', '\u{ab}',
];
const AFTER: &[char] = &[
    '.', ',', ';', ':', '!', '?', ')', ']', '}', '>', '"', '\'', '\u{201d}', '\u{2019}', '\u{bb}',
    '\u{2026}',
];

/// A word, or a hyphenated compound with its parts.
pub(crate) struct Candidate {
    pub whole: Range<usize>,
    pub parts: Vec<Range<usize>>,
}

/// `word` as dictionaries spell: composed, with a plain apostrophe and
/// hyphen, and without soft hyphens.
pub(crate) fn normalized(word: &str) -> Cow<'_, str> {
    let plain = |c: char| match c {
        CURLY_APOSTROPHE => Some('\''),
        '\u{2010}' | '\u{2011}' => Some('-'),
        SOFT_HYPHEN => None,
        other => Some(other),
    };
    if is_nfc(word) && word.chars().all(|c| plain(c) == Some(c)) {
        Cow::Borrowed(word)
    } else {
        Cow::Owned(word.chars().filter_map(plain).nfc().collect())
    }
}

/// `word` in lowercase, where its first letter is its only capital.
pub(crate) fn decapitalised(word: &str) -> Option<String> {
    let mut letters = word.chars();
    let first = letters.next().filter(|c| c.is_uppercase())?;
    let rest = letters.as_str();
    if rest.chars().any(char::is_uppercase) {
        return None;
    }
    Some(first.to_lowercase().chain(rest.chars()).collect())
}

/// `word` with its first letter in uppercase.
pub(crate) fn capitalised(word: &str) -> String {
    let mut letters = word.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// Whether a word is one a dictionary could know: it has a letter, no digit
/// and no underscore, and its script divides words.
pub(crate) fn is_checked(word: &str) -> bool {
    let undivided = |c: char| UNDIVIDED.iter().any(|&(a, b)| (a..=b).contains(&c));
    word.chars().any(char::is_alphabetic)
        && !word
            .chars()
            .any(|c| c.is_numeric() || c == '_' || undivided(c))
}

/// Whether a stretch without spaces is an address, a path, or a name from a
/// program or a file system, none of whose pieces is a word.
fn is_address(stretch: &str) -> bool {
    let core = stretch.trim_start_matches(BEFORE).trim_end_matches(AFTER);
    // A handle or a tag.
    if core.len() > 1 && core.starts_with(['@', '#']) {
        return true;
    }
    // A web address, or a name with an underscore.
    if core.contains("://") || core.starts_with("www.") || core.contains('_') {
        return true;
    }
    let letters: Vec<char> = core.chars().collect();
    // A dot or an at sign with a letter or digit on each side: a host, a
    // file, a mail address or an abbreviation such as `e.g.`.
    if letters
        .windows(3)
        .any(|w| matches!(w[1], '.' | '@') && w[0].is_alphanumeric() && w[2].is_alphanumeric())
    {
        return true;
    }
    // A path: from a root, from here or home, from a drive, or with two or
    // more separators (one is how `and/or` is written).
    let separator = |c: char| c == '/' || c == '\\';
    let drive =
        matches!(letters.as_slice(), [a, ':', b, ..] if a.is_ascii_alphabetic() && separator(*b));
    (letters.len() > 1 && letters.first().is_some_and(|&c| separator(c)))
        || core.starts_with("./")
        || core.starts_with("../")
        || core.starts_with("~/")
        || drive
        || letters.iter().filter(|&&c| separator(c)).count() > 1
}

/// The words of one stretch without spaces, which starts `from` bytes into
/// the text.
fn words_of(stretch: &str, from: usize) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    for (at, word) in stretch.unicode_word_indices() {
        let range = from + at..from + at + word.len();
        let joined = out
            .last()
            .is_some_and(|last| HYPHENS.contains(&&stretch[last.whole.end - from..at]));
        match out.last_mut() {
            Some(last) if joined => {
                last.whole.end = range.end;
                last.parts.push(range);
            }
            _ => out.push(Candidate {
                whole: range.clone(),
                parts: vec![range],
            }),
        }
    }
    out
}

/// The words of `text`, in the order they stand.
pub(crate) fn candidates(text: &str) -> impl Iterator<Item = Candidate> + '_ {
    text.split(char::is_whitespace)
        .filter(|stretch| !stretch.is_empty() && !is_address(stretch))
        .flat_map(|stretch| {
            // `split` gives slices of `text`, so the difference of their
            // addresses is where one starts.
            words_of(stretch, stretch.as_ptr() as usize - text.as_ptr() as usize)
        })
}
