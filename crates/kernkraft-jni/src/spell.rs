// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Spelling behind request strings, as `dev.kern.spellbridge.KernkraftSpell`
//! and for the words of a deck. Places are UTF-16 code units, as Java counts
//! them. The bundled English dictionaries are always there; the application
//! adds the files the user picked.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use kernkraft_fs::NoProgress;
use kernkraft_pdf_engine::{Fields, WireError};
use kernkraft_spell::{utf16_places, DictionarySource, SpellError, Speller, TextKind, UserWords};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::guard::run;

/// The dictionaries and the user's words.
pub struct Spelling {
    speller: RwLock<Arc<Speller>>,
    words: Mutex<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DictionariesRequest {
    /// The `.dic` or `.aff` file of each dictionary the user picked, the
    /// other of the two beside it.
    files: Vec<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckRequest {
    text: String,
    /// A BCP 47 tag, such as `en-GB`.
    language: String,
    /// Skips code, maths, HTML, link targets and front matter.
    #[serde(default)]
    markdown: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SuggestRequest {
    word: String,
    language: String,
    most: usize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WordsRequest {
    words: Vec<String>,
}

pub(crate) fn wire(error: &SpellError) -> WireError {
    WireError::new(error.kind(), error.to_string())
}

fn object(value: Value) -> Fields {
    match value {
        Value::Object(fields) => fields,
        _ => Fields::new(),
    }
}

/// The picked files come first, so that one of them stands for its language
/// where the bundle has it too.
fn made(files: Vec<PathBuf>, words: &[String]) -> Speller {
    let mut sources: Vec<DictionarySource> =
        files.into_iter().map(DictionarySource::File).collect();
    sources.push(DictionarySource::Bundled);
    Speller::new(sources, UserWords::new(words))
}

impl Default for Spelling {
    fn default() -> Self {
        Self::new()
    }
}

impl Spelling {
    pub fn new() -> Spelling {
        Spelling {
            speller: RwLock::new(Arc::new(made(Vec::new(), &[]))),
            words: Mutex::default(),
        }
    }

    pub(crate) fn speller(&self) -> Arc<Speller> {
        self.speller
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn words(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        // The list is written whole, so a panic elsewhere leaves it sound.
        self.words.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the picked dictionaries. The answer has `problems`, one for
    /// each file that is not a dictionary.
    pub fn set_dictionaries(&self, request: &str) -> String {
        run(request, |request: DictionariesRequest| {
            let speller = made(request.files, &self.words());
            let problems: Vec<String> =
                speller.problems().iter().map(ToString::to_string).collect();
            *self.speller.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(speller);
            // Words set while it was being made went to the one it replaces.
            let words = UserWords::new(self.words().iter());
            self.speller().set_words(words);
            Ok(object(json!({ "problems": problems })))
        })
    }

    /// The `languages` there is a dictionary for, each with `tag` and, for a
    /// picked one, `path`.
    pub fn languages(&self, request: &str) -> String {
        run(request, |_: Empty| {
            let speller = self.speller();
            let languages: Vec<Value> = speller
                .languages()
                .into_iter()
                .map(|l| json!({ "tag": l.tag, "path": l.path }))
                .collect();
            let problems: Vec<String> =
                speller.problems().iter().map(ToString::to_string).collect();
            Ok(object(
                json!({ "languages": languages, "problems": problems }),
            ))
        })
    }

    /// The `words` of a text no dictionary knows, each `from`, `to`, `word`.
    pub fn check(&self, request: &str) -> String {
        run(request, |request: CheckRequest| {
            let kind = match request.markdown {
                true => TextKind::Markdown,
                false => TextKind::Plain,
            };
            let found = self
                .speller()
                .check(&request.text, &request.language, kind, &NoProgress)
                .map_err(|e| wire(&e))?;
            let words: Vec<Value> = utf16_places(&request.text, found)
                .into_iter()
                .map(|w| json!({ "from": w.range.start, "to": w.range.end, "word": w.word }))
                .collect();
            Ok(object(json!({ "words": words })))
        })
    }

    pub fn suggest(&self, request: &str) -> String {
        run(request, |request: SuggestRequest| {
            let suggestions = self
                .speller()
                .suggest(&request.word, &request.language, request.most)
                .map_err(|e| wire(&e))?;
            Ok(object(json!({ "suggestions": suggestions })))
        })
    }

    /// Replaces the user's own words, which count in every language.
    pub fn set_words(&self, request: &str) -> String {
        run(request, |request: WordsRequest| {
            *self.words() = request.words.clone();
            self.speller().set_words(UserWords::new(&request.words));
            Ok(Fields::new())
        })
    }
}

/// The spelling the JNI exports use.
pub fn spelling() -> &'static Spelling {
    static SPELLING: OnceLock<Spelling> = OnceLock::new();
    SPELLING.get_or_init(Spelling::new)
}
