// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The documents an app has open, by handle, for the adapters: an app in another language
//! holds a number in place of a [`CodeDocument`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::document::{Change, CodeDocument, DocumentError};
use crate::errors::CodeError;
use crate::highlight::Span;

/// Open documents, shared between threads. Calls on one document wait for each other; calls
/// on different ones do not.
#[derive(Default)]
pub struct CodeDocuments(Mutex<Open>);

#[derive(Default)]
struct Open {
    /// The last handle given out. None is given out twice.
    last: i64,
    documents: HashMap<i64, Arc<Mutex<CodeDocument>>>,
}

impl CodeDocuments {
    /// Opens a document ([`CodeDocument::open`]) and returns its handle.
    pub fn open(&self, language: &str, text: String) -> Result<i64, DocumentError> {
        let document = CodeDocument::open(language, text)?;
        let mut open = self.lock();
        open.last += 1;
        let handle = open.last;
        open.documents
            .insert(handle, Arc::new(Mutex::new(document)));
        Ok(handle)
    }

    /// Closes a document. A call already working on it ends as it would have.
    pub fn close(&self, handle: i64) -> Result<(), DocumentError> {
        match self.lock().documents.remove(&handle) {
            Some(_) => Ok(()),
            None => Err(DocumentError::UnknownHandle(handle)),
        }
    }

    /// See [`CodeDocument::edit`].
    pub fn edit(
        &self,
        handle: i64,
        revision: u64,
        changes: &[Change],
    ) -> Result<u64, DocumentError> {
        self.with(handle, |document| document.edit(revision, changes))
    }

    /// See [`CodeDocument::highlight`].
    pub fn highlight(
        &self,
        handle: i64,
        revision: u64,
        from: usize,
        to: usize,
    ) -> Result<Vec<Span>, DocumentError> {
        self.with(handle, |document| document.highlight(revision, from, to))
    }

    /// See [`CodeDocument::check`].
    pub fn check(&self, handle: i64, revision: u64) -> Result<Vec<CodeError>, DocumentError> {
        self.with(handle, |document| document.check(revision))
    }

    fn with<T>(
        &self,
        handle: i64,
        work: impl FnOnce(&mut CodeDocument) -> Result<T, DocumentError>,
    ) -> Result<T, DocumentError> {
        let document = self.lock().documents.get(&handle).cloned();
        let document = document.ok_or(DocumentError::UnknownHandle(handle))?;
        let mut document = document
            .lock()
            .map_err(|_| DocumentError::Poisoned(handle))?;
        work(&mut document)
    }

    fn lock(&self) -> MutexGuard<'_, Open> {
        // Nothing can panic while the list is locked and half changed.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
