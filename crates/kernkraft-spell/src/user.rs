// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The words the user added. Each is taken in the case forms Hunspell takes
//! a dictionary word in: a lowercase word also capitalised and in capitals,
//! any other also in capitals. Each may take `'s`.

use std::collections::HashSet;

use crate::words::normalized;

/// The user's own words, which count in every language.
#[derive(Debug, Clone, Default)]
pub struct UserWords {
    as_written: HashSet<String>,
    in_capitals: HashSet<String>,
}

impl UserWords {
    #[must_use]
    pub fn new<S: AsRef<str>>(words: impl IntoIterator<Item = S>) -> UserWords {
        let as_written: HashSet<String> = words
            .into_iter()
            .map(|w| normalized(w.as_ref()).into_owned())
            .collect();
        let in_capitals = as_written.iter().map(|w| w.to_uppercase()).collect();
        UserWords {
            as_written,
            in_capitals,
        }
    }

    /// Whether `word`, already normalized, is one of the user's.
    pub(crate) fn accepts(&self, word: &str) -> bool {
        self.accepts_form(word)
            || word
                .strip_suffix("'s")
                .or_else(|| word.strip_suffix("'S"))
                .is_some_and(|stem| self.accepts_form(stem))
    }

    fn accepts_form(&self, word: &str) -> bool {
        if self.as_written.contains(word) {
            return true;
        }
        let mut letters = word.chars();
        let capitalised = letters.next().is_some_and(char::is_uppercase)
            && letters.as_str() == letters.as_str().to_lowercase();
        if capitalised && self.as_written.contains(&word.to_lowercase()) {
            return true;
        }
        word == word.to_uppercase() && self.in_capitals.contains(word)
    }
}
