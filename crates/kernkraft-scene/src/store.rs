// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a painter keeps from one painting to the next: decoded pictures, and
//! the shadows and reflections of groups. An entry is found by everything that
//! went into it, byte for byte, so a kept picture is never another's. The
//! least recently used go first when the store is full.

use std::collections::HashMap;
use std::rc::Rc;

use skia_safe::Image;

use crate::brush::Picture;
use crate::key::Pin;

#[derive(Clone)]
pub(crate) enum Kept {
    /// A picture step's decoded pixels; none where its crop leaves nothing.
    Picture(Rc<Option<Picture>>),
    /// The decoded pixels of a tiled fill.
    Tile(Image),
    /// A shadow or reflection, its first pixel `x` and `y` from the whole
    /// pixels of the place it was drawn for.
    Effect { image: Image, x: i64, y: i64 },
}

struct Entry {
    kept: Kept,
    /// What the key names by address. Holding them keeps any other value from
    /// taking the same address while the entry lives.
    pins: Vec<Pin>,
    bytes: usize,
    used: u64,
}

#[derive(Default)]
pub(crate) struct Store {
    budget: usize,
    /// Whether the painting under way may keep shadows and reflections.
    pub casting: bool,
    held: usize,
    clock: u64,
    entries: HashMap<Box<[u8]>, Entry>,
    /// How many pictures of each sort have been made and offered to the store.
    #[cfg(test)]
    pub made: Made,
}

#[cfg(test)]
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Made {
    pub pictures: u32,
    pub effects: u32,
}

impl Store {
    /// The most bytes the kept pictures may take together.
    pub fn budget(&self) -> usize {
        self.budget
    }

    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.held
    }

    pub fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
        self.make_room(0);
    }

    pub fn get(&mut self, key: &[u8]) -> Option<Kept> {
        self.clock += 1;
        let entry = self.entries.get_mut(key)?;
        entry.used = self.clock;
        Some(entry.kept.clone())
    }

    /// Keeps `kept`, which takes `bytes`, unless it is larger than the whole
    /// budget.
    pub fn put(&mut self, key: Box<[u8]>, kept: Kept, pins: Vec<Pin>, bytes: usize) {
        #[cfg(test)]
        match kept {
            Kept::Effect { .. } => self.made.effects += 1,
            Kept::Picture(_) | Kept::Tile(_) => self.made.pictures += 1,
        }
        let bytes = bytes.saturating_add(key.len());
        if bytes > self.budget {
            return;
        }
        self.drop_dead();
        self.make_room(bytes);
        self.clock += 1;
        let entry = Entry {
            kept,
            pins,
            bytes,
            used: self.clock,
        };
        self.held += bytes;
        if let Some(old) = self.entries.insert(key, entry) {
            self.held -= old.bytes;
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.held = 0;
    }

    /// Lets go of what was made from a picture or face nothing else holds: no
    /// step can name it again.
    fn drop_dead(&mut self) {
        let held = &mut self.held;
        self.entries.retain(|_, entry| {
            let alive = entry.pins.iter().all(Pin::alive);
            if !alive {
                *held -= entry.bytes;
            }
            alive
        });
    }

    fn make_room(&mut self, bytes: usize) {
        while self.held > self.budget.saturating_sub(bytes) {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone());
            let Some(entry) = oldest.and_then(|key| self.entries.remove(&key)) else {
                return;
            };
            self.held -= entry.bytes;
        }
    }
}
