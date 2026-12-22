// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Syntax errors in code: what tree-sitter could not fit into the grammar. A missing symbol
//! (such as a closing brace) is reported where it should have been; text that does not fit
//! is reported as unexpected. Each app words the message from the kind and the symbol.
//! Only the languages tree-sitter parses here are checked.

use std::ops::ControlFlow;
use std::time::Instant;

use tree_sitter::{Node, ParseOptions, ParseState, Parser};

use crate::highlight::Utf16Index;
use crate::tree;

/// The most errors one check reports.
pub const MAX_ERRORS: usize = 100;

/// What went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The symbol should be here and is not.
    Missing,
    /// The text here does not fit; the symbol is where it starts.
    Unexpected,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::Missing => "missing",
            ErrorKind::Unexpected => "unexpected",
        }
    }
}

/// One syntax error, in UTF-16 units of the text. A missing symbol has `from == to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeError {
    pub from: usize,
    pub to: usize,
    pub kind: ErrorKind,
    pub symbol: String,
}

/// Languages coloured with another language's grammar, or with one that does not accept their
/// own syntax: checking them would mark valid code, so they are coloured and not checked.
const UNCHECKED: &[&str] = &[
    "c-header",
    "zsh",
    "closure-stylesheets-gss",
    "sqlite",
    "mariadb-sql",
    "ms-sql",
    "plsql",
    "cql",
];

/// The at-rules whose condition tree-sitter-css 0.25 cannot read when it uses range syntax
/// (`@media (width >= 600px)`), which every current browser supports.
const CONDITION_RULES: &[&str] = &["@media", "@container", "@supports"];

/// Whether byte `at` of CSS `text` lies in the condition of one of [`CONDITION_RULES`]: from
/// the at-keyword to its `{`.
fn in_condition(text: &str, at: usize) -> bool {
    let Some(before) = text.get(..at) else {
        return false;
    };
    let rest = &text[at..];
    if CONDITION_RULES.iter().any(|rule| rest.starts_with(rule)) {
        return true;
    }
    let start = before.rfind(['{', '}', ';']).map_or(0, |i| i + 1);
    let segment = before[start..].trim_start();
    CONDITION_RULES.iter().any(|rule| segment.starts_with(rule))
}

/// The longest symbol reported for unexpected text, in characters.
const SYMBOL_CHARS: usize = 24;

/// Syntax errors in `text` for language id `language`, at most [`MAX_ERRORS`], in order.
/// Languages tree-sitter does not parse here give none, and so does a text longer than
/// [`crate::MAX_CODE_UNITS`].
pub fn check(language: &str, text: &str) -> Vec<CodeError> {
    if UNCHECKED.contains(&language)
        || text.len() > crate::highlight::MAX_CODE_UNITS * 3
        || text.encode_utf16().count() > crate::highlight::MAX_CODE_UNITS
    {
        return Vec::new();
    }
    let Some(config) = tree::configuration(language) else {
        return Vec::new();
    };
    let mut parser = Parser::new();
    if parser.set_language(&config.language).is_err() {
        return Vec::new();
    }
    // Deeply nested broken text can take seconds to parse; past the budget, nothing is
    // reported rather than holding the caller.
    let started = Instant::now();
    let mut progress = |_: &ParseState| {
        if started.elapsed() > tree::BUDGET {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let bytes = text.as_bytes();
    let Some(tree) = parser.parse_with_options(
        &mut |at, _| bytes.get(at..).unwrap_or_default(),
        None,
        Some(ParseOptions::new().progress_callback(&mut progress)),
    ) else {
        return Vec::new();
    };
    let index = Utf16Index::new(text);
    let mut out = Vec::new();
    let mut cursor = tree.walk();
    // Walk only into nodes that hold an error, without recursion: deep nesting is common in
    // broken files.
    'walk: loop {
        let node = cursor.node();
        let mut descend = node.has_error() && !node.is_error() && !node.is_missing();
        if (node.is_missing() || node.is_error())
            && language == "css"
            && in_condition(text, node.start_byte())
        {
            descend = false;
        } else if node.is_missing() {
            let at = index.utf16_at(node.start_byte());
            out.push(CodeError {
                from: at,
                to: at,
                kind: ErrorKind::Missing,
                symbol: node.kind().to_string(),
            });
        } else if node.is_error() {
            out.push(unexpected(node, text, &index));
            descend = false;
        }
        if out.len() >= MAX_ERRORS {
            break;
        }
        if descend && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                continue 'walk;
            }
            if !cursor.goto_parent() {
                break 'walk;
            }
        }
    }
    out
}

/// An error node: its range, and its first piece of text as the symbol.
fn unexpected(node: Node, text: &str, index: &Utf16Index) -> CodeError {
    let first = first_leaf(node);
    let symbol: String = text
        .get(first.start_byte()..first.end_byte())
        .unwrap_or("")
        .trim()
        .chars()
        .take(SYMBOL_CHARS)
        .collect();
    let symbol = if symbol.is_empty() {
        text.get(node.start_byte()..node.end_byte())
            .unwrap_or("")
            .trim()
            .chars()
            .take(SYMBOL_CHARS)
            .collect()
    } else {
        symbol
    };
    CodeError {
        from: index.utf16_at(node.start_byte()),
        to: index.utf16_at(node.end_byte()),
        kind: ErrorKind::Unexpected,
        symbol,
    }
}

fn first_leaf(node: Node) -> Node {
    let mut n = node;
    while let Some(child) = n.child(0) {
        n = child;
    }
    n
}
