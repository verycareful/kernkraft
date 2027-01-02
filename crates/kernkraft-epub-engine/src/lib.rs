// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Open books behind handles. Each request is typed, and answered as JSON
//! fields, with picture bytes apart, as `kernkraft-pdf-engine` answers for
//! PDFs. Every place in a block's text is a UTF-16 code unit, as Java and
//! JavaScript count them; `kernkraft-epub` counts bytes.

mod wire;

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;

use kernkraft_epub::{
    Book, Changed, EpubError, FindOptions, Limits, Match, NewBook, Question, Saved,
};
use kernkraft_pdf_engine::jobs::Jobs;
use kernkraft_pdf_engine::registry::Registry;
use kernkraft_pdf_engine::{Fields, JobId, JobRequest, WireError};
use serde::Deserialize;
use serde_json::{json, Value};

pub use wire::{EditOp, WireMatch, WireQuestion, WireStyle};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenRequest {
    pub path: PathBuf,
    pub job: Option<JobId>,
}

/// A new book, written at `path`, never over a file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CreateRequest {
    pub path: PathBuf,
    pub title: String,
    pub author: String,
    /// A BCP 47 tag.
    pub language: String,
    pub chapter_title: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandleRequest {
    pub handle: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChapterRequest {
    pub handle: i64,
    pub chapter: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageRequest {
    pub handle: i64,
    pub entry: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditRequest {
    pub handle: i64,
    pub op: EditOp,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FindRequest {
    pub handle: i64,
    pub query: String,
    #[serde(default)]
    pub match_case: bool,
    #[serde(default)]
    pub whole_word: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplaceRequest {
    pub handle: i64,
    pub matches: Vec<WireMatch>,
    pub with: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveRequest {
    pub handle: i64,
    /// Where to save as, or a copy to; the book's own file where `None`.
    pub path: Option<PathBuf>,
    /// Writes to `path` and stays with the book's own file.
    #[serde(default)]
    pub copy: bool,
    /// Writes over a file already at `path`.
    #[serde(default)]
    pub replace: bool,
    /// The questions the user has agreed to.
    #[serde(default)]
    pub accepted: Vec<WireQuestion>,
}

fn wire_error(error: EpubError) -> WireError {
    let kind = match &error {
        EpubError::Archive(inner) => return WireError::new("Archive", inner.to_string()),
        EpubError::NotABook(_) => "NotABook",
        EpubError::Drm(_) => "Drm",
        EpubError::Malformed { .. } => "Malformed",
        EpubError::NoChapter(_) => "NoChapter",
        EpubError::NoBlock(_) => "NoBlock",
        EpubError::NoImage(_) => "NoImage",
        EpubError::Encoding { .. } => "Encoding",
        EpubError::NoPlace { .. } => "NoPlace",
        EpubError::BadValue(_) => "BadValue",
        EpubError::Refused(_) => "Refused",
        EpubError::Cancelled => "Cancelled",
    };
    WireError::new(kind, error.to_string())
}

fn object(value: Value) -> Fields {
    match value {
        Value::Object(fields) => fields,
        _ => Fields::new(),
    }
}

fn chapter_list(book: &Book) -> Value {
    book.chapters()
        .iter()
        .map(|c| json!({ "id": c.id, "path": c.path, "title": c.title, "linear": c.linear }))
        .collect()
}

/// The book's table of contents, each entry with the chapter it leads to. A
/// book whose contents cannot be read has none.
fn contents(book: &Book) -> Value {
    book.table_of_contents()
        .unwrap_or_default()
        .into_iter()
        .map(|entry| {
            let chapter = entry
                .path
                .and_then(|path| book.chapters().iter().find(|c| c.path == path))
                .map(|c| &c.id);
            json!({
                "title": entry.title,
                "chapter": chapter,
                "anchor": entry.anchor,
                "level": entry.level,
            })
        })
        .collect()
}

/// The details of the book itself.
fn details(book: &Book, fields: &mut Fields) {
    fields.insert("title".to_owned(), json!(book.title()));
    fields.insert("authors".to_owned(), json!(book.authors()));
    fields.insert("language".to_owned(), json!(book.language()));
    fields.insert("rightToLeft".to_owned(), json!(book.pages_right_to_left()));
}

/// Where the book stands: whether it can undo and redo, and has changes the
/// last save does not.
fn standing(book: &Book, fields: &mut Fields) {
    fields.insert("canUndo".to_owned(), json!(book.can_undo()));
    fields.insert("canRedo".to_owned(), json!(book.can_redo()));
    fields.insert("modified".to_owned(), json!(book.is_modified()));
}

/// What a step changed, with what the application needs to show it again.
fn changed(book: &Book, changed: &Changed) -> Result<Fields, WireError> {
    let mut fields = object(json!({
        "chapters": changed.chapters,
        "structure": changed.structure,
        "metadata": changed.metadata,
        "added": changed.added,
    }));
    if let Some(caret) = changed.caret {
        let chapter = changed.chapters.first().map(String::as_str).unwrap_or("");
        let text = block_text(book, chapter, caret.block)?;
        fields.insert(
            "caret".to_owned(),
            json!({ "block": caret.block, "offset": wire::units(&text, caret.offset)? }),
        );
    }
    if changed.structure {
        fields.insert("chapterList".to_owned(), chapter_list(book));
        fields.insert("contents".to_owned(), contents(book));
    }
    if changed.metadata {
        details(book, &mut fields);
    }
    standing(book, &mut fields);
    Ok(fields)
}

fn block_text(book: &Book, chapter: &str, block: usize) -> Result<String, WireError> {
    let mut blocks = book.blocks(chapter).map_err(wire_error)?;
    if block >= blocks.len() {
        return Err(wire_error(EpubError::NoBlock(block)));
    }
    Ok(blocks.swap_remove(block).text)
}

/// Every open book.
#[derive(Default)]
pub struct Engine {
    sessions: Registry<Book>,
    jobs: Jobs,
    limits: Limits,
}

/// Whether the file at `path` may not be written.
fn read_only(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }

    pub fn cancel(&self, request: JobRequest) -> Fields {
        self.jobs.cancel(request.job)
    }

    fn opened(&self, book: Book, path: &Path) -> Fields {
        let mut fields = Fields::new();
        details(&book, &mut fields);
        standing(&book, &mut fields);
        // Saving replaces the file whatever its mode, so a host has to ask.
        fields.insert("readOnly".to_owned(), json!(read_only(path)));
        fields.insert("chapters".to_owned(), chapter_list(&book));
        fields.insert("contents".to_owned(), contents(&book));
        fields.insert("handle".to_owned(), json!(self.sessions.insert(book)));
        fields
    }

    pub fn open(&self, request: OpenRequest) -> Result<Fields, WireError> {
        let running = self.jobs.begin(request.job, None)?;
        let path = request.path.clone();
        let book = Book::open(&request.path, &self.limits, &running).map_err(wire_error)?;
        Ok(self.opened(book, &path))
    }

    pub fn create(&self, request: CreateRequest) -> Result<Fields, WireError> {
        let path = request.path.clone();
        let new = NewBook {
            title: request.title,
            author: request.author,
            language: request.language,
            chapter_title: request.chapter_title,
        };
        let book = Book::create(&request.path, new).map_err(wire_error)?;
        Ok(self.opened(book, &path))
    }

    pub fn close(&self, request: HandleRequest) -> Fields {
        self.jobs.cancel_for(request.handle);
        let mut fields = Fields::new();
        fields.insert(
            "closed".to_owned(),
            json!(self.sessions.remove(request.handle)),
        );
        fields
    }

    pub fn blocks(&self, request: ChapterRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |book| {
            let blocks = book.blocks(&request.chapter).map_err(wire_error)?;
            let blocks: Vec<Value> = blocks.iter().map(wire::block).collect();
            Ok(object(json!({ "blocks": blocks })))
        })
    }

    /// A picture's bytes, with its media type in `type`.
    pub fn image(&self, request: ImageRequest) -> Result<(Fields, Vec<u8>), WireError> {
        self.sessions.with(request.handle, |book| {
            let (bytes, kind) = book.image(&request.entry).map_err(wire_error)?;
            Ok((
                object(json!({ "type": kind, "length": bytes.len() })),
                bytes,
            ))
        })
    }

    pub fn edit(&self, request: EditRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |book| {
            let op = request
                .op
                .into_op(|chapter, block| block_text(book, chapter, block))?;
            let made = book.apply(op).map_err(wire_error)?;
            changed(book, &made)
        })
    }

    pub fn undo(&self, request: HandleRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |book| {
            let made = book.undo().unwrap_or_default();
            changed(book, &made)
        })
    }

    pub fn redo(&self, request: HandleRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |book| {
            let made = book.redo().unwrap_or_default();
            changed(book, &made)
        })
    }

    pub fn find(&self, request: FindRequest) -> Result<Fields, WireError> {
        let options = FindOptions {
            match_case: request.match_case,
            whole_word: request.whole_word,
        };
        self.sessions.with(request.handle, |book| {
            let found = book.find(&request.query, options).map_err(wire_error)?;
            let mut texts = Texts::default();
            let matches = found
                .into_iter()
                .map(|found| {
                    let text = texts.of(book, &found.chapter, found.block)?;
                    Ok(WireMatch {
                        found: found.found,
                        from: wire::units(text, found.from)?,
                        to: wire::units(text, found.to)?,
                        chapter: found.chapter,
                        block: found.block,
                    })
                })
                .collect::<Result<Vec<_>, WireError>>()?;
            Ok(object(json!({ "matches": matches })))
        })
    }

    pub fn replace(&self, request: ReplaceRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |book| {
            let mut texts = Texts::default();
            let matches = request
                .matches
                .iter()
                .map(|wanted| {
                    let text = texts.of(book, &wanted.chapter, wanted.block)?;
                    Ok(Match {
                        found: wanted.found.clone(),
                        from: wire::bytes(text, wanted.from)?,
                        to: wire::bytes(text, wanted.to)?,
                        chapter: wanted.chapter.clone(),
                        block: wanted.block,
                    })
                })
                .collect::<Result<Vec<_>, WireError>>()?;
            let made = book.replace(&matches, &request.with).map_err(wire_error)?;
            changed(book, &made)
        })
    }

    /// Saves. The answer has `saved`, and in `asks` what the user has to agree
    /// to before anything is written.
    pub fn save(&self, request: SaveRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |book| {
            let accepted: Vec<Question> = request.accepted.iter().map(|&q| q.into()).collect();
            let outcome = match &request.path {
                None => book.save(&accepted),
                Some(path) if request.copy => book.save_copy(path, request.replace, &accepted),
                Some(path) => book.save_as(path, request.replace, &accepted),
            }
            .map_err(wire_error)?;
            let (saved, asks): (bool, Vec<WireQuestion>) = match outcome {
                Saved::Written => (true, Vec::new()),
                Saved::Asks(asks) => (false, asks.into_iter().map(Into::into).collect()),
            };
            Ok(object(json!({
                "saved": saved,
                "asks": asks,
                "modified": book.is_modified(),
            })))
        })
    }
}

/// The block texts of chapters already read, for turning places from bytes to
/// code units and back.
#[derive(Default)]
struct Texts(HashMap<String, Vec<String>>);

impl Texts {
    fn of(&mut self, book: &Book, chapter: &str, block: usize) -> Result<&str, WireError> {
        if !self.0.contains_key(chapter) {
            let blocks = book.blocks(chapter).map_err(wire_error)?;
            self.0.insert(
                chapter.to_owned(),
                blocks.into_iter().map(|b| b.text).collect(),
            );
        }
        self.0
            .get(chapter)
            .and_then(|blocks| blocks.get(block))
            .map(String::as_str)
            .ok_or_else(|| wire_error(EpubError::NoBlock(block)))
    }
}
