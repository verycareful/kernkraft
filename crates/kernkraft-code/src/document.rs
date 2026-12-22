// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! An open source file. The app opens it once, passes on each change to its text, and asks for
//! the colours of a range or for the syntax errors. What was read of the text is kept from one
//! question to the next, so a question costs what changed and what is asked for, not the whole
//! text.
//!
//! Every change and question names the revision it is about. One that is not the document's is
//! refused, so an app whose text has got out of step opens the document again rather than
//! show colours of another text.

use crate::errors::Checked;
use crate::highlight::{cut_to_units, Highlights, Utf16Index, MAX_CODE_UNITS};
use crate::languages::language_by_id;
use crate::lines::LineColours;
#[cfg(feature = "grammars")]
use crate::{
    check,
    layers::{Edit, TreeColours},
    tree,
};
use crate::{legacy, sublime};

/// Why a call on an open document was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DocumentError {
    #[error("not a code language: {0}")]
    UnknownLanguage(String),
    #[error("no open code document has the handle {0}")]
    UnknownHandle(i64),
    /// The document is at revision `current`; the call named `asked`. Nothing was changed.
    #[error("the code document is at revision {current}, not {asked}")]
    WrongRevision { current: u64, asked: u64 },
    /// A change is out of order, past the end of the text, or cuts a surrogate pair. Nothing
    /// was changed.
    #[error("change {index} does not fit the text")]
    BadChange { index: usize },
    /// An earlier call on the document panicked, so what it holds cannot be trusted.
    #[error("an earlier call on the code document with handle {0} panicked")]
    Poisoned(i64),
}

impl DocumentError {
    /// The error's name for programs, as the apps receive it.
    pub fn kind(&self) -> &'static str {
        match self {
            DocumentError::UnknownLanguage(_) => "UnknownLanguage",
            DocumentError::UnknownHandle(_) => "UnknownHandle",
            DocumentError::WrongRevision { .. } => "WrongRevision",
            DocumentError::BadChange { .. } => "BadChange",
            DocumentError::Poisoned(_) => "SessionPoisoned",
        }
    }
}

/// UTF-16 code units `from..to` of a text replaced by `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

/// What colours a document.
enum Engine {
    #[cfg(feature = "grammars")]
    Trees(TreeColours),
    Lines(Box<dyn LineColours>),
    /// kernkraft does not colour the language.
    None,
}

fn engine(language: &str) -> Engine {
    #[cfg(feature = "grammars")]
    if let Some(config) = tree::config(language) {
        return Engine::Trees(TreeColours::new(config));
    }
    sublime::colours(language)
        .or_else(|| legacy::colours(language))
        .map_or(Engine::None, Engine::Lines)
}

/// An open source file.
pub struct CodeDocument {
    text: String,
    index: Utf16Index,
    revision: u64,
    engine: Engine,
}

impl CodeDocument {
    /// Opens `text`, a file in the language `language` (a [`crate::Language::id`]), as
    /// revision 0.
    pub fn open(language: &str, text: String) -> Result<Self, DocumentError> {
        let Some(language) = language_by_id(language) else {
            return Err(DocumentError::UnknownLanguage(language.to_owned()));
        };
        Ok(Self {
            index: Utf16Index::new(&text),
            text,
            revision: 0,
            engine: engine(language.id),
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Makes `changes` to the text of `revision` and returns the revision that gives, one
    /// higher. The changes are in order, do not overlap, and all count in the text as it was
    /// before any of them.
    pub fn edit(&mut self, revision: u64, changes: &[Change]) -> Result<u64, DocumentError> {
        self.is_at(revision)?;
        let mut text = String::with_capacity(self.text.len());
        let mut places = Vec::with_capacity(changes.len());
        let mut kept = 0;
        for (index, change) in changes.iter().enumerate() {
            let bad = DocumentError::BadChange { index };
            let (Some(from), Some(to)) = (self.byte_of(change.from), self.byte_of(change.to))
            else {
                return Err(bad);
            };
            if from < kept || to < from {
                return Err(bad);
            }
            text.push_str(&self.text[kept..from]);
            text.push_str(&change.text);
            places.push(from..to);
            kept = to;
        }
        text.push_str(&self.text[kept..]);
        match &mut self.engine {
            #[cfg(feature = "grammars")]
            Engine::Trees(trees) => {
                let edits = places.into_iter().zip(changes);
                let edits = edits.map(|(replaced, change)| Edit {
                    replaced,
                    text: &change.text,
                });
                trees.changed(&self.text, edits);
            }
            Engine::Lines(lines) => {
                if let Some(first) = places.first() {
                    lines.changed_from(first.start);
                }
            }
            Engine::None => {}
        }
        self.index = Utf16Index::new(&text);
        self.text = text;
        self.revision += 1;
        Ok(self.revision)
    }

    /// The coloured spans of the text of `revision` that touch UTF-16 code units `from..to`,
    /// each cut to that range, in order and not overlapping, and whether all of the range was
    /// read. A language that kernkraft does not colour has none.
    pub fn highlight(
        &mut self,
        revision: u64,
        from: usize,
        to: usize,
    ) -> Result<Highlights, DocumentError> {
        self.is_at(revision)?;
        let too_long = self.index.units() > MAX_CODE_UNITS;
        if from >= to || too_long {
            return Ok(Highlights {
                spans: Vec::new(),
                complete: !too_long,
            });
        }
        let text = &self.text;
        let start = self.index.byte_at(text, from);
        let end = self.index.byte_at(text, to);
        let (pieces, complete) = match &mut self.engine {
            #[cfg(feature = "grammars")]
            Engine::Trees(trees) => trees.pieces(text, start, end),
            Engine::Lines(lines) => lines.pieces(text, start, end),
            Engine::None => (Vec::new(), true),
        };
        Ok(Highlights {
            spans: cut_to_units(pieces, text, &self.index, from, to),
            complete,
        })
    }

    /// The syntax errors of the text of `revision`, at most [`crate::MAX_ERRORS`], in order, and
    /// whether all of the text was read. Languages tree-sitter does not parse here give none.
    pub fn check(&mut self, revision: u64) -> Result<Checked, DocumentError> {
        self.is_at(revision)?;
        Ok(match &mut self.engine {
            #[cfg(feature = "grammars")]
            Engine::Trees(trees) => {
                if self.index.units() > MAX_CODE_UNITS {
                    Checked {
                        errors: Vec::new(),
                        complete: false,
                    }
                } else {
                    check::errors(&self.text, &self.index, trees)
                }
            }
            _ => Checked {
                errors: Vec::new(),
                complete: true,
            },
        })
    }

    fn is_at(&self, asked: u64) -> Result<(), DocumentError> {
        let current = self.revision;
        if asked == current {
            Ok(())
        } else {
            Err(DocumentError::WrongRevision { current, asked })
        }
    }

    /// The byte offset of UTF-16 offset `units`, or none past the end or inside a surrogate
    /// pair.
    fn byte_of(&self, units: usize) -> Option<usize> {
        let byte = self.index.byte_at(&self.text, units);
        (self.index.utf16_at(&self.text, byte) == units).then_some(byte)
    }
}
