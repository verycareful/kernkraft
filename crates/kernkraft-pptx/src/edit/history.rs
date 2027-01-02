// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Undo and redo. A step keeps the parts it changed as they were and as they
//! became; a part shares every element nobody edited with its copies, so a
//! step costs about what it changed. The oldest steps go when the history
//! outgrows its bytes, so there is no limit on their number.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use crate::deck::Part;

use super::{Changed, TextPosition, TextTarget};

/// What a step of typing or deleting can be joined with.
#[derive(Debug, Clone, Copy)]
pub(super) struct Typing {
    pub target: TextTarget,
    /// Where the next letter goes, or where the next deletion ends.
    pub at: TextPosition,
    pub deleting: bool,
    pub when: Instant,
}

/// A part before a step and after it.
pub(super) type Change = (Arc<Part>, Arc<Part>);

pub(super) struct Step {
    pub name: String,
    pub parts: Vec<Change>,
    pub changed: Changed,
    pub typing: Option<Typing>,
    /// The state the deck is in before the step, and after it.
    before: u64,
    after: u64,
    bytes: usize,
}

fn weigh(parts: &[Change]) -> usize {
    parts
        .iter()
        .map(|(before, after)| {
            after.doc.bytes_beyond(&before.doc) + before.doc.bytes_beyond(&after.doc)
        })
        .sum()
}

pub(super) struct History {
    done: VecDeque<Step>,
    undone: Vec<Step>,
    /// The redo steps an open group has set aside, put back if it is abandoned.
    stashed: Vec<Step>,
    /// Names the deck's state; 0 is the deck as opened.
    current: u64,
    next: u64,
    held: usize,
    budget: usize,
    /// While a group is open no step is dropped, so that it can be taken back.
    grouping: bool,
}

impl History {
    pub fn new(budget: usize) -> History {
        History {
            done: VecDeque::new(),
            undone: Vec::new(),
            stashed: Vec::new(),
            current: 0,
            next: 1,
            held: 0,
            budget,
            grouping: false,
        }
    }

    pub fn state(&self) -> u64 {
        self.current
    }

    /// What the last step can be joined with.
    pub fn typing(&self) -> Option<Typing> {
        self.done.back().and_then(|step| step.typing)
    }

    pub fn last_changed(&self) -> Option<&Changed> {
        self.done.back().map(|step| &step.changed)
    }

    /// Whether a step was recorded at `mark` or after it.
    pub fn changed_since(&self, mark: u64) -> bool {
        self.done.back().is_some_and(|step| step.after >= mark)
    }

    /// Makes one step of the last step and the one before it, which left the
    /// deck in `state`.
    pub fn join_after(&mut self, state: u64) {
        if self.done.len() < 2 || self.done[self.done.len() - 2].after != state {
            return;
        }
        let Some(last) = self.done.pop_back() else {
            return;
        };
        if let Some(into) = self.done.back_mut() {
            self.held -= into.bytes + last.bytes;
            join_parts(&mut into.parts, last.parts);
            into.changed.merge(last.changed);
            into.typing = last.typing;
            into.after = last.after;
            into.bytes = weigh(&into.parts);
            self.held += into.bytes;
        }
    }

    /// Ends what the last step can be joined with.
    pub fn seal(&mut self) {
        if let Some(step) = self.done.back_mut() {
            step.typing = None;
        }
    }

    pub fn undo_name(&self) -> Option<&str> {
        self.done.back().map(|step| step.name.as_str())
    }

    pub fn redo_name(&self) -> Option<&str> {
        self.undone.last().map(|step| step.name.as_str())
    }

    fn forget_undone(&mut self) {
        self.held -= self.undone.iter().map(|step| step.bytes).sum::<usize>();
        let gone = std::mem::take(&mut self.undone);
        if self.grouping && self.stashed.is_empty() {
            self.stashed = gone;
        }
    }

    /// Records a step, joined to the last one where `join` says so.
    pub fn record(
        &mut self,
        name: &str,
        parts: Vec<Change>,
        changed: Changed,
        typing: Option<Typing>,
        join: bool,
    ) {
        self.forget_undone();
        let after = self.next;
        self.next += 1;
        match self.done.back_mut().filter(|_| join) {
            Some(last) => {
                self.held -= last.bytes;
                join_parts(&mut last.parts, parts);
                last.changed.merge(changed);
                last.typing = typing;
                last.after = after;
                last.bytes = weigh(&last.parts);
                self.held += last.bytes;
            }
            None => {
                let bytes = weigh(&parts);
                self.held += bytes;
                self.done.push_back(Step {
                    name: name.to_owned(),
                    parts,
                    changed,
                    typing,
                    before: self.current,
                    after,
                    bytes,
                });
            }
        }
        self.current = after;
        self.trim();
    }

    fn trim(&mut self) {
        while !self.grouping && self.held > self.budget && self.done.len() > 1 {
            if let Some(step) = self.done.pop_front() {
                self.held -= step.bytes;
            }
        }
    }

    pub fn undo(&mut self) -> Option<&Step> {
        let step = self.done.pop_back()?;
        self.current = step.before;
        self.undone.push(step);
        self.seal();
        self.undone.last()
    }

    pub fn redo(&mut self) -> Option<&Step> {
        let step = self.undone.pop()?;
        self.current = step.after;
        self.done.push_back(step);
        self.seal();
        self.done.back()
    }

    /// Starts a group and gives the mark that ends it.
    pub fn open_group(&mut self) -> u64 {
        self.seal();
        self.stashed.clear();
        self.grouping = true;
        self.next
    }

    /// Makes one step of all recorded since `mark`.
    pub fn close_group(&mut self, mark: u64, name: &str) {
        self.grouping = false;
        self.stashed.clear();
        let from = self
            .done
            .iter()
            .position(|step| step.after >= mark)
            .unwrap_or(self.done.len());
        let mut steps = self.done.split_off(from).into_iter();
        let Some(mut whole) = steps.next() else {
            return;
        };
        for step in steps {
            self.held -= step.bytes;
            join_parts(&mut whole.parts, step.parts);
            whole.changed.merge(step.changed);
            whole.after = step.after;
        }
        self.held -= whole.bytes;
        whole.bytes = weigh(&whole.parts);
        self.held += whole.bytes;
        name.clone_into(&mut whole.name);
        whole.typing = None;
        self.done.push_back(whole);
        self.trim();
    }

    /// Takes back all recorded since `mark`, and gives the parts to put back,
    /// the newest step's first, with what the steps had changed. What it took
    /// back cannot be redone; what could be redone before the group still can.
    pub fn abandon_group(&mut self, mark: u64) -> (Vec<Arc<Part>>, Changed) {
        self.grouping = false;
        let mut back = Vec::new();
        let mut changed = Changed::default();
        while self.done.back().is_some_and(|step| step.after >= mark) {
            if let Some(step) = self.done.pop_back() {
                self.held -= step.bytes;
                self.current = step.before;
                changed.merge(step.changed);
                back.extend(step.parts.into_iter().map(|(before, _)| before));
            }
        }
        self.trim();
        if !self.stashed.is_empty() {
            self.held += self.stashed.iter().map(|step| step.bytes).sum::<usize>();
            self.undone = std::mem::take(&mut self.stashed);
        }
        (back, changed)
    }
}

/// Adds what a later step changed: each part keeps how it was first and how
/// it is last.
fn join_parts(into: &mut Vec<Change>, later: Vec<Change>) {
    for (before, after) in later {
        match into.iter_mut().find(|(b, _)| b.name == before.name) {
            Some(found) => found.1 = after,
            None => into.push((before, after)),
        }
    }
}
