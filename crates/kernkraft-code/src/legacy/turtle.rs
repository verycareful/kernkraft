// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Turtle, ported from CodeMirror's `turtle.js`. As in the original, a name that starts with
//! a capital letter shows as a comment. The bracket context only feeds indentation, so it is
//! left out.

use super::{is_space, is_word, re, Mode, Stream};

pub(crate) struct Turtle;

#[derive(Default, Clone)]
pub(crate) struct State {
    /// The quote of a literal that goes on to the next line.
    quote: Option<char>,
}

fn literal(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    let mut escaped = false;
    while let Some(ch) = stream.next() {
        if ch == quote && !escaped {
            state.quote = None;
            break;
        }
        escaped = !escaped && ch == '\\';
    }
    Some("string")
}

fn is_operator(c: char) -> bool {
    "*+-<>=&|".contains(c)
}

impl Mode for Turtle {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if let Some(q) = state.quote {
            return literal(stream, state, q);
        }
        if stream.eat_space() {
            return None;
        }
        let ch = stream.next()?;
        if ch == '<' && !stream.peek().is_some_and(|c| is_space(c) || c == '=') {
            stream.match_re(re!(stream r"[^\s\u{a0}>]*>?"));
            return Some("atom");
        }
        if ch == '"' || ch == '\'' {
            state.quote = Some(ch);
            return literal(stream, state, ch);
        }
        if "{}(),.;[]".contains(ch) {
            return None;
        }
        if ch == '#' {
            stream.skip_to_end();
            return Some("comment");
        }
        if is_operator(ch) {
            stream.eat_while(is_operator);
            return None;
        }
        if ch == ':' {
            return Some("operator");
        }
        stream.eat_while(is_word);
        if stream.peek() == Some(':') {
            return Some("variableName.special");
        }
        let word = stream.current();
        if word.eq_ignore_ascii_case("@prefix")
            || word.eq_ignore_ascii_case("@base")
            || word.eq_ignore_ascii_case("a")
        {
            return Some("meta");
        }
        if ch.is_ascii_uppercase() {
            Some("comment")
        } else {
            Some("keyword")
        }
    }
}
