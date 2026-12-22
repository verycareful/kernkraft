// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Syntax errors in code: what tree-sitter could not fit into the grammar. A missing symbol
//! (such as a closing brace) is reported where it should have been; text that does not fit
//! is reported as unexpected. Each app words the message from the kind and the symbol.
//! Only the languages tree-sitter parses here are checked.

use std::borrow::Cow;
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

/// The byte after the line of Ruby `text` that byte `at` lies on, if that line defines a one-line
/// method (`def name = body`). tree-sitter-ruby 0.23 cannot read a command call as the body
/// (`def a = puts "hi"`), which Ruby 3 accepts.
fn one_line_method_end(text: &str, at: usize) -> Option<usize> {
    let (before, after) = (text.get(..at)?, text.get(at..)?);
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let end = at + after.find('\n').unwrap_or(after.len());
    one_line_method_body(&text[start..end]).map(|_| end + 1)
}

/// Where the body starts in a `line` that defines a one-line method.
fn one_line_method_body(line: &str) -> Option<usize> {
    line.match_indices("def").find_map(|(i, def)| {
        let own_word = !line[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_');
        let rest = &line[i + def.len()..];
        let body = own_word.then(|| body_after_def(rest)).flatten()?;
        Some(line.len() - body.len())
    })
}

/// The body in `rest`, what follows a `def`: after a name, perhaps parameters in brackets, and
/// a lone `=`. The `=` of a setter (`def a=(v)`) belongs to its name.
fn body_after_def(rest: &str) -> Option<&str> {
    let name = rest.trim_start();
    if name.len() == rest.len() {
        return None;
    }
    let name_end = name.find(|c: char| c == '(' || c.is_whitespace())?;
    let mut after = &name[name_end..];
    if after.starts_with('(') {
        let mut depth = 0usize;
        let close = after.find(|c| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        after = &after[close + 1..];
    }
    let body = after.trim_start().strip_prefix('=')?;
    (name_end > 0 && !body.starts_with(['=', '~', '>'])).then(|| body.trim_start())
}

/// Ruby `text` with the body of each one-line method that is a command call on its own line
/// replaced by a number of the same length. With several arguments
/// (`def a = raise Error, "no"`) the grammar gives up on the whole class around the method,
/// not only on its line, and errors elsewhere in the class would be lost.
fn without_command_bodies(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let code = line.trim_end();
        match one_line_method_body(code) {
            Some(body) if starts_a_statement(code) && is_whole_command(&code[body..]) => {
                out.push_str(&code[..body]);
                out.push('0');
                out.extend(std::iter::repeat_n(' ', code.len() - body - 1));
                out.push_str(&line[code.len()..]);
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// Whether only words such as `private` come before the `def` of `line`, so that it is not
/// text in a string or a comment.
fn starts_a_statement(line: &str) -> bool {
    line.find("def").is_some_and(|def| {
        line[..def]
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c.is_whitespace())
    })
}

/// Whether `body` is a command call (`name argument`, `receiver.name argument`) that ends where
/// `body` does. Whatever may go on in the next line is not taken for one.
fn is_whole_command(body: &str) -> bool {
    /// Words that open a construct closed by an `end`, so not the name of a command.
    const OPENERS: &[&str] = &["if", "unless", "while", "until", "case", "begin", "for"];
    /// Words after which the next line belongs to the body.
    const CONTINUERS: &[&str] = &["do", "begin", "then", "and", "or", "not"];

    let Some((command, arguments)) = body.split_once(' ') else {
        return false;
    };
    let is_name = command
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '?' | '!' | ':' | '@'));
    let has_argument = arguments
        .trim_start()
        .starts_with(|c: char| c.is_alphanumeric() || "_\"':@$[".contains(c));
    let last_word = body.rsplit(' ').next().unwrap_or(body);
    let ends = body.ends_with(|c: char| {
        c.is_alphanumeric() || matches!(c, '_' | '"' | '\'' | ')' | ']' | '}')
    }) && !CONTINUERS.contains(&last_word);
    let count = |c: char| body.matches(c).count();
    let closed = [('(', ')'), ('[', ']'), ('{', '}')]
        .iter()
        .all(|&(open, close)| count(open) == count(close))
        && count('"') % 2 == 0
        && count('\'') % 2 == 0;
    is_name
        && !OPENERS.contains(&command)
        && has_argument
        && ends
        && closed
        && !body.contains("<<")
        && !body.contains(';')
}

/// If an error at byte `at` marks valid code that the grammar cannot read, the byte before
/// which every further error is one of the same.
fn accepted_to(language: &str, text: &str, at: usize) -> Option<usize> {
    match language {
        "css" => in_condition(text, at).then_some(at + 1),
        "ruby" => one_line_method_end(text, at),
        _ => None,
    }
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
    let parsed = if language == "ruby" {
        Cow::Owned(without_command_bodies(text))
    } else {
        Cow::Borrowed(text)
    };
    let bytes = parsed.as_bytes();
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
    // Errors before this byte are accepted. Errors come in order, so a line is read once,
    // however many it holds.
    let mut accepted_end = 0;
    // Walk only into nodes that hold an error, without recursion: deep nesting is common in
    // broken files.
    'walk: loop {
        let node = cursor.node();
        let mut descend = node.has_error() && !node.is_error() && !node.is_missing();
        let at = node.start_byte();
        let failed = node.is_missing() || node.is_error();
        if failed && at >= accepted_end {
            accepted_end = accepted_to(language, text, at).unwrap_or(accepted_end);
        }
        if failed && at < accepted_end {
            descend = false;
        } else if node.is_missing() {
            let at = index.utf16_at(at);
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
