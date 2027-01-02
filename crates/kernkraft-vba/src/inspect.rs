// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a project holds that someone should see before running any of it:
//! procedures that other programs run by themselves, calls a run would
//! refuse, and text spelt out so that it cannot be read. This is a help to
//! the reader, not the guard: a run reaches only the open deck whatever this
//! finds.

use std::collections::HashSet;

use crate::deck::REFUSED_MEMBERS;
use crate::lex::{self, Token, TokenKind};
use crate::library::REFUSED;
use crate::project::{ModuleKind, Project};

/// The most calls that make a character from its code a procedure may hold
/// before it counts as spelling text out. A few are how VBA writes quotes and
/// line breaks; eight already spell the name of a program.
const MOST_CHARACTER_CODES: usize = 7;

/// What a notice is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// A procedure that runs without being chosen in other programs. Kern
    /// runs none of them unless asked for by name.
    Automatic,
    /// A call that stops a run.
    Refused,
    /// Text made so that it cannot be read in the code.
    HiddenText,
    /// A module that cannot be read well enough to check.
    Unreadable,
}

/// One thing found, where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    pub module: String,
    pub line: u32,
    /// The procedure or the call.
    pub name: String,
}

fn word(token: Option<&Token>) -> Option<String> {
    match token.map(|t| &t.kind) {
        Some(TokenKind::Name(name)) => Some(name.to_ascii_lowercase()),
        _ => None,
    }
}

fn is(token: Option<&Token>, punct: &str) -> bool {
    matches!(token.map(|t| &t.kind), Some(TokenKind::Punct(p)) if *p == punct)
}

fn ends_line(token: Option<&Token>) -> bool {
    matches!(
        token.map(|t| &t.kind),
        None | Some(TokenKind::Newline | TokenKind::End)
    )
}

/// The names the project gives its own things, which hide the library's.
fn declared(modules: &[Vec<Token>]) -> HashSet<String> {
    let mut names = HashSet::new();
    for tokens in modules {
        for at in 0..tokens.len() {
            let Some(found) = word(tokens.get(at)) else {
                continue;
            };
            let before = at.checked_sub(1).and_then(|b| word(tokens.get(b)));
            let declares = matches!(
                before.as_deref(),
                Some("dim" | "sub" | "function" | "const" | "static" | "redim")
            );
            if declares || word(tokens.get(at + 1)).as_deref() == Some("as") {
                names.insert(found);
            }
        }
    }
    names
}

/// The file statement at `at`, as [`crate::VbaError::Refused`] names it.
fn file_statement(tokens: &[Token], at: usize) -> Option<&'static str> {
    let next = tokens.get(at + 1);
    let number = is(next, "#");
    let line = tokens[at + 1..].iter().take_while(|t| !ends_line(Some(t)));
    let holds = |wanted: &[&str]| {
        line.clone()
            .any(|t| word(Some(t)).is_some_and(|w| wanted.contains(&w.as_str())))
    };
    let own = !is(next, "=") && !is(next, ".") && !is(next, "(");
    let spaced = next.is_some_and(|t| t.spaced);
    match word(tokens.get(at))?.as_str() {
        "open" if own && holds(&["for", "as"]) => Some("Open"),
        "close" if number || ends_line(next) || is(next, ":") => Some("Close"),
        "print" if number => Some("Print #"),
        "write" if number => Some("Write #"),
        "input" if number => Some("Input #"),
        "line" if word(next).as_deref() == Some("input") => Some("Line Input #"),
        "get" if own && spaced => Some("Get"),
        "put" if own && spaced => Some("Put"),
        "seek" if number => Some("Seek"),
        "lock" if number => Some("Lock"),
        "unlock" if number => Some("Unlock"),
        "width" if number => Some("Width #"),
        "name" if own && spaced && holds(&["as"]) => Some("Name"),
        _ => None,
    }
}

/// Whether the token at `at` begins a statement.
fn begins_statement(tokens: &[Token], at: usize) -> bool {
    let Some(before) = at.checked_sub(1).and_then(|b| tokens.get(b)) else {
        return true;
    };
    matches!(before.kind, TokenKind::Newline)
        || is(Some(before), ":")
        || matches!(word(Some(before)).as_deref(), Some("then" | "else"))
}

/// Whether a `Sub` of this name in a module of this kind is run by other
/// programs on their own.
fn automatic(name: &str, kind: ModuleKind, events: &HashSet<String>) -> bool {
    let lower = name.to_ascii_lowercase();
    let handles = |of: &str| lower.strip_prefix(of).is_some_and(|r| r.starts_with('_'));
    lower.starts_with("auto_")
        || lower.starts_with("onslideshow")
        || (kind == ModuleKind::Document && name.contains('_'))
        || events.iter().any(|object| handles(object))
}

fn module_notices(
    name: &str,
    kind: ModuleKind,
    tokens: &[Token],
    hidden_names: &HashSet<String>,
    out: &mut Vec<Notice>,
) {
    let events: HashSet<String> = (0..tokens.len())
        .filter(|&at| word(tokens.get(at)).as_deref() == Some("withevents"))
        .filter_map(|at| word(tokens.get(at + 1)))
        .collect();
    let mut codes = 0;
    let mut first_code = 0;
    let mut note = |kind, line, found: &str| {
        out.push(Notice {
            kind,
            module: name.to_owned(),
            line,
            name: found.to_owned(),
        });
    };
    let mut declare_line = None;
    for (at, token) in tokens.iter().enumerate() {
        let TokenKind::Name(written) = &token.kind else {
            continue;
        };
        let lower = written.to_ascii_lowercase();
        let line = token.line;
        // A `Declare` names a function of another library; its own name and
        // parameters are part of the one notice.
        if declare_line == Some(line) {
            continue;
        }
        if lower == "declare" {
            declare_line = Some(line);
            note(NoticeKind::Refused, line, "Declare");
            continue;
        }
        let member = at.checked_sub(1).is_some_and(|b| is(tokens.get(b), "."));
        if matches!(lower.as_str(), "sub" | "function") {
            if let Some(TokenKind::Name(procedure)) = tokens.get(at + 1).map(|t| &t.kind) {
                if automatic(procedure, kind, &events) {
                    note(NoticeKind::Automatic, line, procedure);
                }
            }
            // A procedure's header starts the count of the next. `Exit Sub`
            // and `End Sub` name one without being one.
            let closes = at
                .checked_sub(1)
                .and_then(|b| word(tokens.get(b)))
                .is_some_and(|w| matches!(w.as_str(), "exit" | "end"));
            if !closes {
                codes = 0;
            }
            continue;
        }
        if begins_statement(tokens, at) {
            if let Some(statement) = file_statement(tokens, at) {
                note(NoticeKind::Refused, line, statement);
                continue;
            }
        }
        if member {
            let of_presentations = at
                .checked_sub(2)
                .is_some_and(|b| word(tokens.get(b)).as_deref() == Some("presentations"));
            if of_presentations && matches!(lower.as_str(), "open" | "add" | "open2007") {
                note(
                    NoticeKind::Refused,
                    line,
                    &format!("Presentations.{written}"),
                );
            } else if REFUSED_MEMBERS.contains(&lower.as_str()) {
                note(NoticeKind::Refused, line, written);
            }
            continue;
        }
        if hidden_names.contains(&lower) {
            continue;
        }
        match lower.as_str() {
            "chr" | "chrw" | "chrb" => {
                if codes == 0 {
                    first_code = line;
                }
                codes += 1;
                if codes == MOST_CHARACTER_CODES + 1 {
                    note(NoticeKind::HiddenText, first_code, "Chr");
                }
            }
            "strreverse" => note(NoticeKind::HiddenText, line, written),
            _ if REFUSED.contains(&lower.as_str()) => note(NoticeKind::Refused, line, written),
            _ => {}
        }
    }
}

/// What `project` holds that its reader should know of, in the order it
/// stands.
pub fn inspect(project: &Project) -> Vec<Notice> {
    let mut out = Vec::new();
    let mut modules = Vec::new();
    for module in &project.modules {
        match lex::tokens(&module.source) {
            Ok(tokens) => modules.push((module, tokens)),
            Err(error) => out.push(Notice {
                kind: NoticeKind::Unreadable,
                module: module.name.clone(),
                line: error.line,
                name: module.name.clone(),
            }),
        }
    }
    let all: Vec<Vec<Token>> = modules.iter().map(|(_, t)| t.clone()).collect();
    let names = declared(&all);
    for (module, tokens) in &modules {
        module_notices(&module.name, module.kind, tokens, &names, &mut out);
    }
    out
}
