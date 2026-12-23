// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The elements of a document, by their ids. Copies of a document share
//! them, in blocks, so that a copy costs about what is then changed in it.

use std::mem::size_of;
use std::ops::{Index, IndexMut};
use std::sync::Arc;

use super::Element;

/// The elements of a block: a change copies one block's pointers, and a copy
/// of the document one pointer for each block.
const BLOCK: usize = 32;

#[derive(Clone, Debug, Default)]
pub(super) struct Table {
    blocks: Vec<Arc<Vec<Arc<Element>>>>,
    len: usize,
}

impl Table {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn push(&mut self, element: Arc<Element>) {
        if self.len.is_multiple_of(BLOCK) {
            self.blocks.push(Arc::new(Vec::with_capacity(BLOCK)));
        }
        if let Some(last) = self.blocks.last_mut() {
            Arc::make_mut(last).push(element);
            self.len += 1;
        }
    }

    pub fn set(&mut self, at: usize, element: Arc<Element>) {
        Arc::make_mut(&mut self.blocks[at / BLOCK])[at % BLOCK] = element;
    }

    pub fn shared(&self, at: usize) -> &Arc<Element> {
        &self.blocks[at / BLOCK][at % BLOCK]
    }

    /// The bytes held here that `other` does not share.
    pub fn bytes_beyond(&self, other: &Table) -> usize {
        let mut total = self.blocks.len() * size_of::<Arc<Vec<Arc<Element>>>>();
        for (at, block) in self.blocks.iter().enumerate() {
            let theirs = other.blocks.get(at);
            if theirs.is_some_and(|theirs| Arc::ptr_eq(block, theirs)) {
                continue;
            }
            total += block.len() * size_of::<Arc<Element>>();
            for (place, element) in block.iter().enumerate() {
                let shared = theirs
                    .and_then(|theirs| theirs.get(place))
                    .is_some_and(|theirs| Arc::ptr_eq(element, theirs));
                if !shared {
                    total += element.bytes();
                }
            }
        }
        total
    }
}

impl Index<usize> for Table {
    type Output = Element;

    fn index(&self, at: usize) -> &Element {
        self.shared(at)
    }
}

impl IndexMut<usize> for Table {
    /// Copies the element first where a copy of the document shares it.
    fn index_mut(&mut self, at: usize) -> &mut Element {
        Arc::make_mut(&mut Arc::make_mut(&mut self.blocks[at / BLOCK])[at % BLOCK])
    }
}
