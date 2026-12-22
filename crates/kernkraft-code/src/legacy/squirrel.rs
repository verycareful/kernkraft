// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Squirrel, ported from CodeMirror's `clike.js` with its Squirrel settings. The context stack
//! only feeds indentation, and the original's guess that a name after a type at the top
//! level is a definition needs that stack, so both are left out; a name after `function`,
//! `local` or `class` still shows as a definition.

use super::{is_word, re, Mode, Stream};

pub(crate) struct Squirrel;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    String(char),
    Comment,
    /// A preprocessor line that goes on after a backslash.
    Meta,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    start_of_line: bool,
    prev_was_def_keyword: bool,
}

const KEYWORDS: &str = " base break clone continue const default delete enum extends function in class foreach local resume return this throw typeof yield constructor instanceof static ";
const DEF_KEYWORDS: &str = " function local class ";
const BASIC_TYPES: &str = " int long char short double float unsigned signed void bool ";

fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

fn is_operator(c: char) -> bool {
    "+-*&%=<>!?|/".contains(c)
}

fn is_identifier(c: char) -> bool {
    is_word(c) || c == '$' || c >= '\u{a1}'
}

/// The rest of a preprocessor line; a trailing backslash carries it to the next line.
fn meta(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut next = Tokenize::Base;
    while let Some(ch) = stream.peek() {
        if ch == '\\' && stream.match_re(re!(stream r".$")).is_some() {
            next = Tokenize::Meta;
            break;
        } else if ch == '/' && stream.looking_at(re!(stream r"/[/*]")) {
            break;
        }
        stream.next();
    }
    state.tokenize = next;
    Some("meta")
}

fn string(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    let mut escaped = false;
    let mut end = false;
    while let Some(next) = stream.next() {
        if next == quote && !escaped {
            end = true;
            break;
        }
        escaped = !escaped && next == '\\';
    }
    if end || !escaped {
        state.tokenize = Tokenize::Base;
    }
    Some("string")
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if ch == '/' && maybe_end {
            state.tokenize = Tokenize::Base;
            break;
        }
        maybe_end = ch == '*';
    }
    Some("comment")
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch == '#' && state.start_of_line {
        return meta(stream, state);
    }
    if ch == '"' || ch == '\'' {
        state.tokenize = Tokenize::String(ch);
        return string(stream, state, ch);
    }
    if ch.is_ascii_digit() || ch == '.' {
        stream.backup(1);
        if stream
            .match_re(re!(stream r"(?i)(?:0x[a-f\d]+|0b[01]+|(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)(u|ll?|l|f)?"))
            .is_some()
        {
            return Some("number");
        }
        stream.next();
    }
    if "[]{}(),;:.".contains(ch) {
        return None;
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
    if is_operator(ch) {
        while !stream.looking_at(re!(stream r"/[/*]")) && stream.eat(is_operator).is_some() {}
        return Some("operator");
    }
    stream.eat_while(is_identifier);
    let cur = stream.current();
    if listed(KEYWORDS, cur) {
        return Some("keyword");
    }
    if listed(BASIC_TYPES, cur) || (cur.len() > 2 && cur.ends_with("_t")) {
        return Some("type");
    }
    if matches!(cur, "true" | "false" | "null") {
        return Some("atom");
    }
    Some("variable")
}

impl Mode for Squirrel {
    type State = State;

    fn start(&self) -> State {
        State {
            start_of_line: true,
            ..State::default()
        }
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.sol() {
            state.start_of_line = true;
        }
        if stream.eat_space() {
            return None;
        }
        let mut style = match state.tokenize {
            Tokenize::Base => base(stream, state),
            Tokenize::String(q) => string(stream, state, q),
            Tokenize::Comment => comment(stream, state),
            Tokenize::Meta => meta(stream, state),
        };
        if style == Some("comment") || style == Some("meta") {
            return style;
        }
        if style == Some("variable") && state.prev_was_def_keyword {
            style = Some("def");
        }
        state.prev_was_def_keyword =
            style == Some("keyword") && listed(DEF_KEYWORDS, stream.current());
        state.start_of_line = false;
        style
    }
}
