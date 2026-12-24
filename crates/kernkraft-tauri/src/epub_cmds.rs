// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Books, over `kernkraft-epub-engine`. A book opened from a window belongs
//! to it and is closed with it. `epub_image` answers one frame, as
//! `pdf_render` does: a 32-bit little-endian length, that many bytes of the
//! engine's JSON answer (`type`, `length`), then the picture's bytes.
//! Places in text are UTF-16 code units.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use kernkraft_epub_engine::{
    ChapterRequest, CreateRequest, EditRequest, Engine, FindRequest, HandleRequest, ImageRequest,
    OpenRequest, ReplaceRequest, SaveRequest, WireMatch, WireQuestion,
};
use kernkraft_pdf_engine::{Fields, JobId, JobRequest};
use tauri::Runtime;

use crate::error::WireError;
use crate::pdf_cmds::render_frame;
use crate::state::{lock, Kernkraft};
use crate::wire::WirePath;

/// The open books, and the window each belongs to.
#[derive(Default)]
pub(crate) struct EpubState {
    engine: Engine,
    owners: Mutex<HashMap<i64, String>>,
}

impl<R: Runtime> Kernkraft<R> {
    fn books(&self) -> &Engine {
        &self.0.epub.engine
    }

    fn own_book(&self, fields: &Fields, origin: Option<String>) {
        if let (Some(label), Some(handle)) = (origin, fields.get("handle").and_then(|h| h.as_i64()))
        {
            lock(&self.0.epub.owners).insert(handle, label);
        }
    }

    /// Opens the book at `path`. The answer has `handle`, `title`, `authors`,
    /// `language`, `rightToLeft`, `chapters`, `canUndo`, `canRedo` and
    /// `modified`.
    pub fn epub_open(
        &self,
        path: WirePath,
        job: Option<JobId>,
        origin: Option<String>,
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        let fields = self.books().open(OpenRequest { path, job })?;
        self.own_book(&fields, origin);
        Ok(fields)
    }

    /// Writes a new book at `path`, never over a file, and opens it.
    pub fn epub_create(
        &self,
        path: WirePath,
        title: String,
        author: String,
        language: String,
        chapter_title: String,
        origin: Option<String>,
    ) -> Result<Fields, WireError> {
        let fields = self.books().create(CreateRequest {
            path: PathBuf::try_from(path)?,
            title,
            author,
            language,
            chapter_title,
        })?;
        self.own_book(&fields, origin);
        Ok(fields)
    }

    pub fn epub_close(&self, handle: i64) -> Result<Fields, WireError> {
        lock(&self.0.epub.owners).remove(&handle);
        Ok(self.books().close(HandleRequest { handle }))
    }

    /// A chapter's `blocks`.
    pub fn epub_blocks(&self, handle: i64, chapter: String) -> Result<Fields, WireError> {
        Ok(self.books().blocks(ChapterRequest { handle, chapter })?)
    }

    pub fn epub_image(&self, handle: i64, entry: String) -> Result<Vec<u8>, WireError> {
        let (answer, picture) = self.books().image(ImageRequest { handle, entry })?;
        render_frame(&answer, &picture)
    }

    /// One change. The answer says what changed and where the caret goes.
    pub fn epub_edit(&self, request: EditRequest) -> Result<Fields, WireError> {
        Ok(self.books().edit(request)?)
    }

    pub fn epub_undo(&self, handle: i64) -> Result<Fields, WireError> {
        Ok(self.books().undo(HandleRequest { handle })?)
    }

    pub fn epub_redo(&self, handle: i64) -> Result<Fields, WireError> {
        Ok(self.books().redo(HandleRequest { handle })?)
    }

    /// Every place `query` stands in the book, as `matches`.
    pub fn epub_find(
        &self,
        handle: i64,
        query: String,
        match_case: bool,
        whole_word: bool,
    ) -> Result<Fields, WireError> {
        Ok(self.books().find(FindRequest {
            handle,
            query,
            match_case,
            whole_word,
        })?)
    }

    pub fn epub_replace(
        &self,
        handle: i64,
        matches: Vec<WireMatch>,
        with: String,
    ) -> Result<Fields, WireError> {
        Ok(self.books().replace(ReplaceRequest {
            handle,
            matches,
            with,
        })?)
    }

    /// Saves. The answer has `saved`, `asks` and `modified`.
    pub fn epub_save(
        &self,
        handle: i64,
        path: Option<WirePath>,
        copy: bool,
        replace: bool,
        accepted: Vec<WireQuestion>,
    ) -> Result<Fields, WireError> {
        let path = path.map(PathBuf::try_from).transpose()?;
        Ok(self.books().save(SaveRequest {
            handle,
            path,
            copy,
            replace,
            accepted,
        })?)
    }

    pub fn epub_cancel(&self, job: JobId) -> Result<Fields, WireError> {
        Ok(self.books().cancel(JobRequest { job }))
    }

    pub(crate) fn epub_shutdown(&self, label: Option<&str>) {
        let handles: Vec<i64> = {
            let mut owners = lock(&self.0.epub.owners);
            let handles: Vec<i64> = owners
                .iter()
                .filter(|(_, owner)| label.is_none() || Some(owner.as_str()) == label)
                .map(|(handle, _)| *handle)
                .collect();
            for handle in &handles {
                owners.remove(handle);
            }
            handles
        };
        for handle in handles {
            self.books().close(HandleRequest { handle });
        }
    }
}
