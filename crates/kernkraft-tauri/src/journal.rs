// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The undo journal every command shares, with the labels of its next undo
//! and redo beside it.
//!
//! The journal is held for as long as an undo, a redo, a rename or a create
//! runs: minutes for a large tree, without end on a hung mount. The labels
//! have a lock of their own, held only to read or replace them, so asking
//! for them never waits for a file operation.

use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard};

use kernkraft_fs::Journal;

use crate::fs_cmds::WireUndoState;
use crate::state::lock;

pub(crate) struct SharedJournal {
    journal: Mutex<Journal>,
    /// The labels of `journal` as it was when last released. Locked after
    /// `journal` where both are held.
    labels: Mutex<WireUndoState>,
}

impl SharedJournal {
    pub fn new() -> SharedJournal {
        let journal = Journal::new();
        SharedJournal {
            labels: Mutex::new(WireUndoState::of(&journal)),
            journal: Mutex::new(journal),
        }
    }

    /// Takes the journal, waiting for whatever holds it.
    pub fn lock(&self) -> JournalGuard<'_> {
        JournalGuard {
            journal: lock(&self.journal),
            labels: &self.labels,
            changed: false,
        }
    }

    /// What undo and redo would do, without waiting for the journal. While
    /// something holds it, the answer is the one from before it was taken.
    pub fn labels(&self) -> WireUndoState {
        lock(&self.labels).clone()
    }
}

/// The journal, held. If it was borrowed mutably, its labels are published
/// when the guard is dropped, before the journal is released: also when the
/// change failed, since an undo that fails may still take its entry off.
pub(crate) struct JournalGuard<'a> {
    journal: MutexGuard<'a, Journal>,
    labels: &'a Mutex<WireUndoState>,
    changed: bool,
}

impl Deref for JournalGuard<'_> {
    type Target = Journal;

    fn deref(&self) -> &Journal {
        &self.journal
    }
}

impl DerefMut for JournalGuard<'_> {
    fn deref_mut(&mut self) -> &mut Journal {
        self.changed = true;
        &mut self.journal
    }
}

impl Drop for JournalGuard<'_> {
    fn drop(&mut self) {
        if self.changed {
            // Built before the labels are locked, so a reader waits only for
            // the assignment.
            let now = WireUndoState::of(&self.journal);
            *lock(self.labels) = now;
        }
    }
}
