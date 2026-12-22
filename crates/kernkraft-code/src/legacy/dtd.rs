// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! DTD, ported from CodeMirror's `dtd.js`. The element stack only feeds indentation, so it is
//! left out.

use super::{is_word, Mode, Stream};

pub(crate) struct Dtd;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    Comment,
    Meta,
    String(char),
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut dashes = 0;
    while let Some(ch) = stream.next() {
        if dashes >= 2 && ch == '>' {
            state.tokenize = Tokenize::Base;
            break;
        }
        dashes = if ch == '-' { dashes + 1 } else { 0 };
    }
    Some("comment")
}

fn string(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    let mut escaped = false;
    while let Some(ch) = stream.next() {
        if ch == quote && !escaped {
            state.tokenize = Tokenize::Base;
            break;
        }
        escaped = !escaped && ch == '\\';
    }
    Some("string")
}

fn meta(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    while !stream.eol() {
        if stream.match_str("?>", true, false) {
            state.tokenize = Tokenize::Base;
            break;
        }
        stream.next();
    }
    Some("meta")
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch == '<' && stream.eat_char('!') {
        if stream.eat_while(|c| c == '-') {
            state.tokenize = Tokenize::Comment;
            return comment(stream, state);
        } else if stream.eat_while(is_word) {
            return Some("keyword");
        }
        return None;
    }
    if ch == '<' && stream.eat_char('?') {
        state.tokenize = Tokenize::Meta;
        return Some("meta");
    }
    if ch == '#' && stream.eat_while(is_word) {
        return Some("atom");
    }
    if ch == '|' {
        return Some("keyword");
    }
    if "()[]-.,+?>".contains(ch) {
        return None;
    }
    if ch == '"' || ch == '\'' {
        state.tokenize = Tokenize::String(ch);
        return string(stream, state, ch);
    }
    if stream.eat_while(|c| c.is_ascii_alphanumeric() || c == '?' || c == '+') {
        if stream.current().ends_with(['?', '+']) {
            stream.backup(1);
        }
        return Some("tag");
    }
    if ch == '%' || ch == '*' {
        return Some("number");
    }
    stream.eat_while(|c| is_word(c) || "\\-%.{,".contains(c));
    None
}

impl Mode for Dtd {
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
            Tokenize::Meta => meta(stream, state),
            Tokenize::String(q) => string(stream, state, q),
        }
    }
}
