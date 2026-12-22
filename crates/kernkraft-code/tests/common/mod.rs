// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A text opened for one question.

#![allow(dead_code)]

use kernkraft_code::{CodeDocument, CodeError, Span};

pub fn open(language: &str, text: &str) -> CodeDocument {
    match CodeDocument::open(language, text.to_owned()) {
        Ok(document) => document,
        Err(err) => panic!("{err}"),
    }
}

pub fn highlight(language: &str, text: &str, from: usize, to: usize) -> Vec<Span> {
    match open(language, text).highlight(0, from, to) {
        Ok(found) => found.spans,
        Err(err) => panic!("{err}"),
    }
}

pub fn check(language: &str, text: &str) -> Vec<CodeError> {
    match open(language, text).check(0) {
        Ok(found) => found.errors,
        Err(err) => panic!("{err}"),
    }
}
