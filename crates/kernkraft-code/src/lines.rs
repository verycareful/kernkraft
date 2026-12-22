// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours for the languages read line by line from the top of the text (bat's syntaxes and
//! the CodeMirror modes). The reader's state is saved every few kilobytes, so a question about
//! a range starts at the last saved state above it, and a change to the text drops only the
//! states below it.

use std::time::Instant;

use crate::highlight::{Piece, Pieces, BUDGET};

/// How far apart, in bytes, the saved states are. bat's slower syntaxes read about a kilobyte
/// in a millisecond, so finding the state at a place costs a few milliseconds at most.
const SAVE_EVERY: usize = 4_096;

/// Reads a text one line at a time.
pub(crate) trait LineReader: Send {
    /// What the reader carries from one line to the next.
    type State: Clone + Send;
    /// The state at the top of a text.
    fn start(&self) -> Self::State;
    /// Reads `raw`, one line with its ending, and adds its coloured pieces to `out`, their
    /// offsets counted from the start of the line. False when the rest of the text stays
    /// plain.
    fn read(&mut self, state: &mut Self::State, raw: &str, out: &mut Vec<Piece>) -> bool;
}

/// The colours of one open text.
pub(crate) trait LineColours: Send {
    /// The coloured pieces of the lines of `text` that touch bytes `from..to`, in order.
    fn pieces(&mut self, text: &str, from: usize, to: usize) -> Pieces;
    /// The text changed from byte `at` on.
    fn changed_from(&mut self, at: usize);
}

/// A reader and the states it had on its way through the text.
pub(crate) struct Lines<R: LineReader> {
    reader: R,
    /// The start of a line and the state there, in order.
    saved: Vec<(usize, R::State)>,
    /// The line, by its start, from which the text stays plain.
    plain_from: Option<usize>,
    separator: char,
}

impl<R: LineReader> Lines<R> {
    pub(crate) fn new(reader: R) -> Self {
        Self {
            reader,
            saved: Vec::new(),
            plain_from: None,
            separator: '\n',
        }
    }
}

/// What ends a line of `text`: `\n`, or `\r` in a file that uses only carriage returns
/// (classic Mac).
fn separator(text: &str) -> char {
    if !text.contains('\n') && text.contains('\r') {
        '\r'
    } else {
        '\n'
    }
}

impl<R: LineReader> LineColours for Lines<R> {
    fn pieces(&mut self, text: &str, from: usize, to: usize) -> Pieces {
        let separator = separator(text);
        if separator != self.separator {
            self.separator = separator;
            self.changed_from(0);
        }
        let above = self.saved.partition_point(|&(at, _)| at <= from);
        let (mut at, mut state) = match above.checked_sub(1) {
            Some(i) => self.saved[i].clone(),
            None => (0, self.reader.start()),
        };
        let mut furthest = self.saved.last().map_or(0, |&(at, _)| at);
        let mut out = Vec::new();
        let mut line = Vec::new();
        let mut complete = true;
        let started = Instant::now();
        for raw in text[at..].split_inclusive(separator) {
            if at >= to {
                break;
            }
            if self.plain_from.is_some_and(|plain| at >= plain) {
                complete = false;
                break;
            }
            if at >= furthest + SAVE_EVERY {
                self.saved.push((at, state.clone()));
                furthest = at;
                // Only here, so that each question gets further than the one before.
                if started.elapsed() > BUDGET {
                    complete = false;
                    break;
                }
            }
            line.clear();
            let goes_on = self.reader.read(&mut state, raw, &mut line);
            if at + raw.len() > from {
                out.extend(line.iter().map(|&(s, e, class)| (at + s, at + e, class)));
            }
            if !goes_on {
                self.plain_from = Some(at);
                complete = false;
                break;
            }
            at += raw.len();
        }
        (out, complete)
    }

    fn changed_from(&mut self, at: usize) {
        // A state depends only on the text above it.
        let kept = self.saved.partition_point(|&(saved, _)| saved <= at);
        self.saved.truncate(kept);
        self.plain_from = None;
    }
}
