// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Spelling, over `kernkraft-spell`. Positions are UTF-16 code units, as
//! JavaScript counts them. The dictionaries are listed on first use and each
//! is read when first needed.

use std::path::PathBuf;
use std::sync::OnceLock;

use kernkraft_fs::NoProgress;
use kernkraft_spell::{DictionarySource, SpellError, Speller, TextKind, UserWords};
use serde::Serialize;
use tauri::Runtime;

use crate::error::WireError;
use crate::state::Kernkraft;
use crate::wire::WirePath;

/// Where Linux keeps Hunspell dictionaries.
const SYSTEM_FOLDER: &str = "/usr/share/hunspell";

pub(crate) struct SpellState {
    folders: Option<Vec<PathBuf>>,
    speller: OnceLock<Speller>,
}

impl SpellState {
    pub(crate) fn new(folders: Option<Vec<PathBuf>>) -> SpellState {
        SpellState {
            folders,
            speller: OnceLock::new(),
        }
    }

    fn speller(&self) -> &Speller {
        self.speller.get_or_init(|| {
            let folders = self.folders.clone().unwrap_or_else(|| {
                // A system with no Hunspell folder has no problem to report.
                Some(PathBuf::from(SYSTEM_FOLDER))
                    .filter(|folder| folder.is_dir())
                    .into_iter()
                    .collect()
            });
            let mut sources = vec![DictionarySource::Bundled];
            sources.extend(folders.into_iter().map(DictionarySource::Folder));
            Speller::new(sources, UserWords::default())
        })
    }
}

/// A language there is a dictionary for.
#[derive(Debug, Clone, Serialize)]
pub struct WireLanguage {
    pub tag: String,
    /// The word list; none for a bundled dictionary.
    pub path: Option<WirePath>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WireLanguages {
    pub languages: Vec<WireLanguage>,
    /// The dictionaries or folders that could not be listed, and why.
    pub problems: Vec<String>,
}

/// A word the dictionary does not know, from and to in UTF-16 code units.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WireMisspelling {
    pub from: usize,
    pub to: usize,
    pub word: String,
}

fn wire(error: &SpellError) -> WireError {
    let kind = match error {
        SpellError::NoDictionary(_) => "NoDictionary",
        SpellError::Unreadable { .. } => "Unreadable",
        SpellError::BadDictionary { .. } => "BadDictionary",
        SpellError::Encoding { .. } => "Encoding",
        SpellError::TooLarge { .. } => "TooLarge",
        SpellError::Cancelled => "Cancelled",
        _ => "Spelling",
    };
    WireError {
        kind: kind.to_owned(),
        message: error.to_string(),
        path: None,
        details: None,
    }
}

impl<R: Runtime> Kernkraft<R> {
    pub(crate) fn speller(&self) -> &Speller {
        self.0.spell.speller()
    }

    pub fn spell_languages(&self) -> WireLanguages {
        let speller = self.speller();
        WireLanguages {
            languages: speller
                .languages()
                .into_iter()
                .map(|l| WireLanguage {
                    tag: l.tag,
                    path: l.path.as_ref().map(WirePath::from),
                })
                .collect(),
            problems: speller.problems().iter().map(ToString::to_string).collect(),
        }
    }

    /// The words of `text` the dictionary of `language` does not know.
    /// `markdown` also skips code, maths, HTML, link targets and front
    /// matter.
    pub fn spell_check(
        &self,
        text: &str,
        language: &str,
        markdown: bool,
    ) -> Result<Vec<WireMisspelling>, WireError> {
        let kind = if markdown {
            TextKind::Markdown
        } else {
            TextKind::Plain
        };
        let words = self
            .speller()
            .check(text, language, kind, &NoProgress)
            .map_err(|e| wire(&e))?;
        // The words come in order, so the text is counted once.
        let (mut byte, mut units) = (0, 0);
        Ok(words
            .into_iter()
            .map(|w| {
                units += text[byte..w.range.start].encode_utf16().count();
                byte = w.range.start;
                let to = units + text[w.range].encode_utf16().count();
                WireMisspelling {
                    from: units,
                    to,
                    word: w.word,
                }
            })
            .collect())
    }

    pub fn spell_suggest(
        &self,
        word: &str,
        language: &str,
        most: usize,
    ) -> Result<Vec<String>, WireError> {
        self.speller()
            .suggest(word, language, most)
            .map_err(|e| wire(&e))
    }

    /// Replaces the user's own words, which count in every language.
    pub fn spell_set_words(&self, words: &[String]) {
        self.speller().set_words(UserWords::new(words));
    }
}
