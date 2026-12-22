// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Solr queries, ported from CodeMirror's `solr.js`: quoted strings, operators, numbers and
//! field names.

use super::{is_space, Mode, Stream};

pub(crate) struct Solr;

#[derive(Default, Clone)]
pub(crate) struct State {
    /// Inside a quoted string that goes on to the next line.
    in_string: bool,
}

fn is_string_char(c: char) -> bool {
    !is_space(c) && !"|!+-*?~^&:()[]{}\"\\".contains(c)
}

fn is_number(word: &str) -> bool {
    // JavaScript's `parseFloat(word).toString() === word`: a plain decimal number written the
    // way JavaScript would print it.
    let digits = word.strip_prefix('-').unwrap_or(word);
    let mut parts = digits.splitn(2, '.');
    let whole = parts.next().unwrap_or("");
    let frac = parts.next();
    !whole.is_empty()
        && whole.chars().all(|c| c.is_ascii_digit())
        && (whole == "0" || !whole.starts_with('0'))
        && frac.is_none_or(|f| {
            !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()) && !f.ends_with('0')
        })
        && word != "-0"
}

fn string(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut escaped = false;
    while let Some(next) = stream.next() {
        if next == '"' && !escaped {
            break;
        }
        escaped = !escaped && next == '\\';
    }
    state.in_string = escaped;
    Some("string")
}

impl Mode for Solr {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        if state.in_string {
            return string(stream, state);
        }
        let ch = stream.next()?;
        if ch == '"' {
            string(stream, state)
        } else if "|!+-*?~^&".contains(ch) {
            if ch == '|' || ch == '&' {
                stream.eat_char(ch);
            }
            Some("operator")
        } else if is_string_char(ch) {
            stream.eat_while(is_string_char);
            let word = stream.current();
            if matches!(word, "OR" | "AND" | "NOT" | "TO") {
                Some("operator")
            } else if is_number(word) {
                Some("number")
            } else if stream.peek() == Some(':') {
                Some("propertyName")
            } else {
                Some("string")
            }
        } else {
            None
        }
    }
}
