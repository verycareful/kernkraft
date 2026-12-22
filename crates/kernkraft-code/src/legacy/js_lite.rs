// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A small JavaScript tokeniser for the code inside Pug files. Pug's CodeMirror mode runs
//! CodeMirror's full JavaScript mode there; this one colours the same token kinds (comments,
//! strings and template strings, numbers, keywords, constants, operators and names) without
//! its statement parser.

use super::{is_word, re, Stream};

#[derive(Default, Clone, Copy, PartialEq)]
pub(crate) enum JsState {
    #[default]
    Base,
    Comment,
    Template,
}

const KEYWORDS: &str = " break case catch class const continue debugger default delete do else export extends finally for function if import in instanceof let new of return super switch throw try typeof var void while with yield async await static get set ";
const ATOMS: &str = " true false null undefined NaN Infinity this ";

fn is_operator(c: char) -> bool {
    "+-*&%=<>!?|~^@".contains(c)
}

fn template(stream: &mut Stream, state: &mut JsState) -> Option<&'static str> {
    let mut escaped = false;
    while let Some(ch) = stream.next() {
        if ch == '`' && !escaped {
            *state = JsState::Base;
            break;
        }
        escaped = !escaped && ch == '\\';
    }
    Some("string")
}

fn comment(stream: &mut Stream, state: &mut JsState) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if ch == '/' && maybe_end {
            *state = JsState::Base;
            break;
        }
        maybe_end = ch == '*';
    }
    Some("comment")
}

/// One token of JavaScript; white space reads as none.
pub(crate) fn token(stream: &mut Stream, state: &mut JsState) -> Option<&'static str> {
    match *state {
        JsState::Comment => return comment(stream, state),
        JsState::Template => return template(stream, state),
        JsState::Base => {}
    }
    if stream.eat_space() {
        return None;
    }
    let ch = stream.next()?;
    if ch == '"' || ch == '\'' {
        let mut escaped = false;
        while let Some(next) = stream.next() {
            if next == ch && !escaped {
                break;
            }
            escaped = !escaped && next == '\\';
        }
        return Some("string");
    }
    if ch == '`' {
        *state = JsState::Template;
        return template(stream, state);
    }
    if ch.is_ascii_digit() || (ch == '.' && stream.peek().is_some_and(|c| c.is_ascii_digit())) {
        stream.backup(1);
        stream.match_re(re!(stream r"(?i)0x[\da-f_]+n?|0o[0-7_]+n?|0b[01_]+n?|(?:[\d_]*\.?[\d_]+(?:e[+\-]?\d+)?)n?"));
        return Some("number");
    }
    if ch == '/' {
        if stream.eat_char('*') {
            *state = JsState::Comment;
            return comment(stream, state);
        }
        if stream.eat_char('/') {
            stream.skip_to_end();
            return Some("comment");
        }
        stream.eat_while(is_operator);
        return Some("operator");
    }
    if is_operator(ch) {
        stream.eat_while(is_operator);
        return Some("operator");
    }
    if "[]{}(),;:.".contains(ch) {
        return None;
    }
    if is_word(ch) || ch == '$' || ch >= '\u{a1}' {
        let after_dot = stream.string[..stream.start].trim_end().ends_with('.');
        stream.eat_while(|c| is_word(c) || c == '$' || c >= '\u{a1}');
        let word = stream.current();
        if after_dot {
            return Some("property");
        }
        if KEYWORDS.contains(&format!(" {word} ")) {
            return Some("keyword");
        }
        if ATOMS.contains(&format!(" {word} ")) {
            return Some("atom");
        }
        return Some("variable");
    }
    None
}
