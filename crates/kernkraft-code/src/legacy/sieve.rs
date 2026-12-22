// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Sieve mail filters, ported from CodeMirror's `sieve.js`. Indentation is left out.

use super::{is_word, Mode, Stream};

pub(crate) struct Sieve;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    Comment,
    String,
    MultiLine,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch == '/' && stream.eat_char('*') {
        state.tokenize = Tokenize::Comment;
        return comment(stream, state);
    }
    if ch == '#' {
        stream.skip_to_end();
        return Some("comment");
    }
    if ch == '"' {
        state.tokenize = Tokenize::String;
        return string(stream, state);
    }
    if "{}(),;".contains(ch) {
        return None;
    }
    if ch.is_ascii_digit() {
        stream.eat_while(|c| c.is_ascii_digit());
        stream.eat(|c| "KkMmGg".contains(c));
        return Some("number");
    }
    if ch == ':' {
        stream.eat_while(|c| c.is_ascii_alphabetic() || c == '_');
        stream.eat_while(is_word);
        return Some("operator");
    }
    stream.eat_while(is_word);
    let cur = stream.current();
    if cur == "text" && stream.eat_char(':') {
        state.tokenize = Tokenize::MultiLine;
        return Some("string");
    }
    match cur {
        "if" | "elsif" | "else" | "stop" | "require" => Some("keyword"),
        "true" | "false" | "not" => Some("atom"),
        _ => None,
    }
}

fn multi_line(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if !stream.sol() {
        stream.eat_space();
        if stream.peek() == Some('#') {
            stream.skip_to_end();
            return Some("comment");
        }
        stream.skip_to_end();
        return Some("string");
    }
    if stream.next() == Some('.') && stream.eol() {
        state.tokenize = Tokenize::Base;
    }
    Some("string")
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if maybe_end && ch == '/' {
            state.tokenize = Tokenize::Base;
            break;
        }
        maybe_end = ch == '*';
    }
    Some("comment")
}

fn string(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut escaped = false;
    while let Some(ch) = stream.next() {
        if ch == '"' && !escaped {
            break;
        }
        escaped = !escaped && ch == '\\';
    }
    if !escaped {
        state.tokenize = Tokenize::Base;
    }
    Some("string")
}

impl Mode for Sieve {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        match state.tokenize {
            Tokenize::Base => base(stream, state),
            Tokenize::Comment => comment(stream, state),
            Tokenize::String => string(stream, state),
            Tokenize::MultiLine => multi_line(stream, state),
        }
    }
}
