// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Yacas, ported from CodeMirror's `yacas.js`. The scope stack only feeds indentation, so it
//! is left out.

use super::{re, Mode, Stream};

pub(crate) struct Yacas;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    String,
    Comment,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

const ID: &str = r"(?:[a-zA-Z\$'][a-zA-Z0-9\$']*)";

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch == '"' {
        state.tokenize = Tokenize::String;
        return string(stream, state);
    }
    if ch == '/' {
        if stream.eat_char('*') {
            state.tokenize = Tokenize::Comment;
            return comment(stream, state);
        }
        if stream.eat_char('/') {
            stream.skip_to_end();
            return Some("comment");
        }
    }
    stream.backup(1);
    if stream.match_re(re!(stream r"\d+ *#")).is_some() {
        return Some("qualifier");
    }
    if stream
        .match_re(re!(stream r"(?:(?:\.\d+|\d+\.\d*|\d+)(?:[eE][+-]?\d+)?)"))
        .is_some()
    {
        return Some("number");
    }
    if stream.match_re(re!(stream format!("{ID}?_{ID}"))).is_some() {
        return Some("variableName.special");
    }
    if stream
        .match_re(re!(stream r"(?:\[|\]|\{|\}|\(|\))"))
        .is_some()
    {
        return Some("bracket");
    }
    if stream.match_re(re!(stream format!(r"{ID}\s*\("))).is_some() {
        stream.backup(1);
        return Some("variableName.function");
    }
    if stream.match_re(re!(stream ID)).is_some() {
        return Some("variable");
    }
    if stream
        .match_re(re!(stream r"(?:\\|\+|\-|\*|/|,|;|\.|:|@|~|=|>|<|&|\||_|`|'|\^|\?|!|%|#)"))
        .is_some()
    {
        return Some("operator");
    }
    Some("error")
}

fn string(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut end = false;
    let mut escaped = false;
    while let Some(next) = stream.next() {
        if next == '"' && !escaped {
            end = true;
            break;
        }
        escaped = !escaped && next == '\\';
    }
    if end && !escaped {
        state.tokenize = Tokenize::Base;
    }
    Some("string")
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut prev = None;
    while let Some(next) = stream.next() {
        if prev == Some('*') && next == '/' {
            state.tokenize = Tokenize::Base;
            break;
        }
        prev = Some(next);
    }
    Some("comment")
}

impl Mode for Yacas {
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
            Tokenize::String => string(stream, state),
            Tokenize::Comment => comment(stream, state),
        }
    }
}
