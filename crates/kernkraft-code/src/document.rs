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

use tree_sitter::{InputEdit, Point};

use crate::check::{self, CodeError};
use crate::highlight::{cut_to_units, Span, Utf16Index, MAX_CODE_UNITS};
use crate::languages::language_by_id;
use crate::layers::TreeColours;
use crate::lines::LineColours;
use crate::{legacy, sublime, tree};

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
    Trees(TreeColours),
    Lines(Box<dyn LineColours>),
    /// kernkraft does not colour the language.
    None,
}

fn engine(language: &str) -> Engine {
    if let Some(config) = tree::config(language) {
        return Engine::Trees(TreeColours::new(config));
    }
    sublime::colours(language)
        .or_else(|| legacy::colours(language))
        .map_or(Engine::None, Engine::Lines)
}

/// An open source file.
pub struct CodeDocument {
    language: &'static str,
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
            language: language.id,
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
        let mut edits = Vec::with_capacity(changes.len());
        let mut kept = 0;
        let mut place = Point::new(0, 0);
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
            let start = after(place, &self.text[kept..from]);
            place = after(start, &self.text[from..to]);
            edits.push(InputEdit {
                start_byte: from,
                old_end_byte: to,
                new_end_byte: from + change.text.len(),
                start_position: start,
                old_end_position: place,
                new_end_position: after(start, &change.text),
            });
            kept = to;
        }
        text.push_str(&self.text[kept..]);
        // From the last to the first, each edit leaves the positions of the others as they are.
        edits.reverse();
        match &mut self.engine {
            Engine::Trees(trees) => trees.changed(&edits),
            Engine::Lines(lines) => {
                if let Some(first) = edits.last() {
                    lines.changed_from(first.start_byte);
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
    /// each cut to that range, in order and not overlapping. Empty for a language that
    /// kernkraft does not colour, and for a text longer than [`MAX_CODE_UNITS`].
    pub fn highlight(
        &mut self,
        revision: u64,
        from: usize,
        to: usize,
    ) -> Result<Vec<Span>, DocumentError> {
        self.is_at(revision)?;
        if from >= to || self.index.units() > MAX_CODE_UNITS {
            return Ok(Vec::new());
        }
        let text = &self.text;
        let start = self.index.byte_at(text, from);
        let end = self.index.byte_at(text, to);
        let pieces = match &mut self.engine {
            Engine::Trees(trees) => trees.pieces(text, start, end),
            Engine::Lines(lines) => lines.pieces(text, start, end),
            Engine::None => Vec::new(),
        };
        Ok(cut_to_units(pieces, text, &self.index, from, to))
    }

    /// The syntax errors of the text of `revision`, at most [`crate::MAX_ERRORS`], in order.
    /// Languages tree-sitter does not parse here give none, and so does a text longer than
    /// [`MAX_CODE_UNITS`].
    pub fn check(&mut self, revision: u64) -> Result<Vec<CodeError>, DocumentError> {
        self.is_at(revision)?;
        Ok(match &mut self.engine {
            Engine::Trees(trees) if self.index.units() <= MAX_CODE_UNITS => {
                check::errors(self.language, &self.text, &self.index, trees)
            }
            _ => Vec::new(),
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

/// The place `text` ends at when it starts at `start`: rows from 0, columns in bytes.
fn after(start: Point, text: &str) -> Point {
    match text.rfind('\n') {
        Some(last) => Point::new(
            start.row + text.bytes().filter(|&b| b == b'\n').count(),
            text.len() - last - 1,
        ),
        None => Point::new(start.row, start.column + text.len()),
    }
}
