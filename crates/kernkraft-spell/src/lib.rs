// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Spelling for every editor in both apps, against Hunspell dictionaries.
//!
//! A [`Speller`] is made from the places dictionaries are: the English ones
//! bundled here, a folder such as the system's, or a file the user picked.
//! [`Speller::check`] gives the words of a text it does not know, as byte
//! ranges, and [`Speller::suggest`] what could be meant. Nothing is ever
//! changed in the text, and nothing is downloaded.

mod charsets;
mod error;
mod language;
mod markdown;
mod sources;
mod user;
mod words;

use std::collections::HashSet;
use std::ops::Range;
use std::sync::{Arc, PoisonError, RwLock};

use kernkraft_fs::Progress;

pub use error::SpellError;
pub use sources::{DictionarySource, Language, MAX_DICTIONARY_BYTES};
pub use user::UserWords;

/// How a text is to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    /// Every word is checked, but for addresses, paths and numbers.
    Plain,
    /// Markdown: code, maths, HTML, link targets and front matter are
    /// skipped as well.
    Markdown,
}

/// A word that is not in the dictionary, and the bytes of the text it takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misspelling {
    pub range: Range<usize>,
    pub word: String,
}

/// Each misspelling's place as UTF-16 code units of `text`, the way Java and
/// JavaScript count, with the word. `words` stand in the order they are in
/// the text, as [`Speller::check`] gives them, so the text is counted once.
#[must_use]
pub fn utf16_places(text: &str, words: Vec<Misspelling>) -> Vec<Misspelling> {
    let (mut byte, mut units) = (0, 0);
    words
        .into_iter()
        .map(|w| {
            units += text[byte..w.range.start].encode_utf16().count();
            byte = w.range.start;
            let to = units + text[w.range].encode_utf16().count();
            Misspelling {
                range: units..to,
                word: w.word,
            }
        })
        .collect()
}

/// The words between two looks at whether a check was cancelled.
const WORDS_PER_LOOK: usize = 256;

/// The dictionaries of the places it was made from, each read when first
/// needed and then kept, and the user's own words.
pub struct Speller {
    dictionaries: Vec<sources::Dictionary>,
    problems: Vec<SpellError>,
    words: RwLock<Arc<UserWords>>,
}

impl Speller {
    /// Where two sources have one language, the earlier one is used. A source
    /// that cannot be listed is left out and told by [`Speller::problems`].
    #[must_use]
    pub fn new(sources: Vec<DictionarySource>, words: UserWords) -> Speller {
        let (dictionaries, problems) = sources::list(&sources);
        Speller {
            dictionaries,
            problems,
            words: RwLock::new(Arc::new(words)),
        }
    }

    /// The languages there is a dictionary for.
    #[must_use]
    pub fn languages(&self) -> Vec<Language> {
        self.dictionaries
            .iter()
            .map(sources::Dictionary::language)
            .collect()
    }

    /// What could not be listed when the speller was made.
    #[must_use]
    pub fn problems(&self) -> &[SpellError] {
        &self.problems
    }

    /// Replaces the user's own words.
    pub fn set_words(&self, words: UserWords) {
        *self.words.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(words);
    }

    /// The words of `text` that the dictionary of `language` (a BCP 47 tag,
    /// such as `en-GB`) does not know, in the order they stand. Text marked
    /// as being in no language has none.
    pub fn check(
        &self,
        text: &str,
        language: &str,
        kind: TextKind,
        cancel: &dyn Progress,
    ) -> Result<Vec<Misspelling>, SpellError> {
        if language::is_none(language) {
            return Ok(Vec::new());
        }
        let dictionary = self.dictionary(language)?;
        let user = self.user_words();
        let masked;
        let text_to_read = match kind {
            TextKind::Plain => text,
            TextKind::Markdown => {
                masked = markdown::mask(text);
                &masked
            }
        };
        let known = |word: &str| {
            let word = words::normalized(word);
            user.accepts(&word) || dictionary.check(&word)
        };
        let mut found = Vec::new();
        for (at, candidate) in words::candidates(text_to_read).enumerate() {
            if at % WORDS_PER_LOOK == 0 && cancel.is_cancelled() {
                return Err(SpellError::Cancelled);
            }
            // A hyphenated word the dictionary has as a whole is right,
            // whatever its parts are.
            if candidate.parts.len() > 1 && known(&text[candidate.whole.clone()]) {
                continue;
            }
            for range in candidate.parts {
                let word = &text[range.clone()];
                if words::is_checked(word) && !known(word) {
                    found.push(Misspelling {
                        word: word.to_owned(),
                        range,
                    });
                }
            }
        }
        Ok(found)
    }

    /// At most `most` words that `word` could be meant as, the likeliest
    /// first. For a capitalised word the matches of its lowercase form come
    /// first, capitalised.
    pub fn suggest(
        &self,
        word: &str,
        language: &str,
        most: usize,
    ) -> Result<Vec<String>, SpellError> {
        let dictionary = self.dictionary(language)?;
        let asked = words::normalized(word);
        let mut found = Vec::new();
        if let Some(lower) = words::decapitalised(&asked) {
            dictionary.suggest(&lower, &mut found);
            for suggestion in &mut found {
                *suggestion = words::capitalised(suggestion);
            }
        }
        let mut own = Vec::new();
        dictionary.suggest(&asked, &mut own);
        found.extend(own);
        let mut seen = HashSet::new();
        found.retain(|suggestion| seen.insert(suggestion.clone()));
        found.truncate(most);
        // Suggestions keep the apostrophe the text is written with.
        if word.contains(words::CURLY_APOSTROPHE) {
            for suggestion in &mut found {
                *suggestion = suggestion.replace('\'', words::CURLY_APOSTROPHE_STR);
            }
        }
        Ok(found)
    }

    fn user_words(&self) -> Arc<UserWords> {
        self.words
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn dictionary(&self, language: &str) -> Result<Arc<spellbook::Dictionary>, SpellError> {
        let at = language::choose(
            language,
            self.dictionaries.iter().map(sources::Dictionary::name),
        )
        .ok_or_else(|| SpellError::NoDictionary(language.to_owned()))?;
        self.dictionaries[at].load()
    }
}
