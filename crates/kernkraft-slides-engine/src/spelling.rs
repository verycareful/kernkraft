// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The words of a slide no dictionary knows. Each stretch of text is checked
//! in the language the deck gives it, and text with none in the user's.

use std::collections::BTreeSet;

use kernkraft_fs::Progress;
use kernkraft_pdf_engine::jobs::Running;
use kernkraft_pdf_engine::{Fields, JobId, WireError};
use kernkraft_pptx::{LanguageText, SlideId};
use kernkraft_spell::{SpellError, Speller, TextKind};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::editing::target_fields;
use crate::{cancelled, object, wire, Engine};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpellingRequest {
    pub handle: i64,
    pub slide: u32,
    /// The user's language, for text the deck names none for.
    pub language: String,
    pub job: Option<JobId>,
}

fn spell(error: &SpellError) -> WireError {
    let kind = match error {
        SpellError::Cancelled => "Cancelled",
        _ => "Spelling",
    };
    WireError::new(kind, error.to_string())
}

impl Engine {
    /// The slide's `marks`, each a `target`, `from`, `to`, `word` and the
    /// `language` it was checked in, and the languages `missing` a
    /// dictionary, whose text has no marks.
    pub fn spelling(
        &self,
        request: SpellingRequest,
        speller: &Speller,
    ) -> Result<Fields, WireError> {
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        let texts = self.sessions.with(request.handle, |session| {
            session
                .edit
                .language_texts(SlideId(request.slide))
                .map_err(|e| wire(&e))
        })?;
        let mut marks = Vec::new();
        let mut missing = BTreeSet::new();
        for (done, one) in texts.iter().enumerate() {
            cancelled(&running)?;
            running.report(done as u64, texts.len() as u64, "checking");
            check(
                one,
                &request.language,
                speller,
                &running,
                &mut marks,
                &mut missing,
            )?;
        }
        Ok(object(json!({ "marks": marks, "missing": missing })))
    }
}

/// Checks a paragraph once in each of its languages, keeping what starts in
/// that language's own text, so that a word is read whole.
fn check(
    one: &LanguageText,
    fallback: &str,
    speller: &Speller,
    running: &Running<'_>,
    marks: &mut Vec<Value>,
    missing: &mut BTreeSet<String>,
) -> Result<(), WireError> {
    let tag = |given: &Option<String>| {
        given
            .as_deref()
            .filter(|tag| !tag.is_empty())
            .unwrap_or(fallback)
            .to_owned()
    };
    let languages: BTreeSet<String> = one.languages.iter().map(|(given, _)| tag(given)).collect();
    let units = |at: usize| one.text[..at].encode_utf16().count();
    let mut found = Vec::new();
    for language in languages {
        let words = match speller.check(&one.text, &language, TextKind::Plain, running) {
            Ok(words) => words,
            Err(SpellError::NoDictionary(asked)) => {
                missing.insert(asked);
                continue;
            }
            Err(error) => return Err(spell(&error)),
        };
        for word in words {
            let here = one
                .languages
                .iter()
                .any(|(given, range)| range.contains(&word.range.start) && tag(given) == language);
            if here {
                found.push((word, language.clone()));
            }
        }
    }
    found.sort_by_key(|(word, _)| word.range.start);
    for (word, language) in found {
        let place = |at: usize| json!({ "paragraph": one.paragraph, "offset": units(at) });
        marks.push(json!({
            "target": target_fields(one.target),
            "from": place(word.range.start),
            "to": place(word.range.end),
            "word": word.word,
            "language": language,
        }));
    }
    Ok(())
}
