// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Mathematica (Wolfram Language), ported from CodeMirror's `mathematica.js`.

use super::{re, Mode, Stream};

pub(crate) struct Mathematica;

#[derive(Default, Clone, Copy, PartialEq)]
enum Tokenize {
    #[default]
    Base,
    String,
    Comment,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    comment_level: u32,
}

const ID: &str = r"[a-zA-Z\$][a-zA-Z0-9\$]*";
const FLOAT: &str = r"(?:\.\d+|\d+\.\d*|\d+)";
const FLOAT_BASE: &str = r"(?:\.\w+|\w+\.\w*|\w+)";

fn precision() -> String {
    format!(r"(?:`(?:`?{FLOAT})?)")
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch == '"' {
        state.tokenize = Tokenize::String;
        return string(stream, state);
    }
    if ch == '(' && stream.eat_char('*') {
        state.comment_level += 1;
        state.tokenize = Tokenize::Comment;
        return comment(stream, state);
    }
    stream.backup(1);
    let base_form = re!(stream format!(
        r"(?:(?:\d+)(?:\^\^{FLOAT_BASE}{}?(?:\*\^[+-]?\d+)?))",
        precision()
    ));
    let float_form = re!(stream format!(r"(?:{FLOAT}{}?(?:\*\^[+-]?\d+)?)", precision()));
    if stream.match_re(base_form).is_some() || stream.match_re(float_form).is_some() {
        return Some("number");
    }
    if stream
        .match_re(re!(stream r"(?:In|Out)\[[0-9]*\]"))
        .is_some()
    {
        return Some("atom");
    }
    if stream
        .match_re(re!(stream r"([a-zA-Z\$][a-zA-Z0-9\$]*(?:`[a-zA-Z0-9\$]+)*::usage)"))
        .is_some()
    {
        return Some("meta");
    }
    if stream
        .match_re(re!(stream r"([a-zA-Z\$][a-zA-Z0-9\$]*(?:`[a-zA-Z0-9\$]+)*::[a-zA-Z\$][a-zA-Z0-9\$]*):?"))
        .is_some()
    {
        return Some("string.special");
    }
    if stream
        .match_re(re!(stream r"([a-zA-Z\$][a-zA-Z0-9\$]*\s*:)(?:(?:[a-zA-Z\$][a-zA-Z0-9\$]*)|(?:[^:=>~@\^\&\*\)\[\]'\?,\|])).*"))
        .is_some()
        || stream.match_re(re!(stream r"[a-zA-Z\$][a-zA-Z0-9\$]*_+[a-zA-Z\$][a-zA-Z0-9\$]*")).is_some()
        || stream.match_re(re!(stream r"[a-zA-Z\$][a-zA-Z0-9\$]*_+")).is_some()
        || stream.match_re(re!(stream r"_+[a-zA-Z\$][a-zA-Z0-9\$]*")).is_some()
    {
        return Some("variableName.special");
    }
    if stream
        .match_re(re!(stream r"\\\[[a-zA-Z\$][a-zA-Z0-9\$]*\]"))
        .is_some()
    {
        return Some("character");
    }
    if stream
        .match_re(re!(stream r"(?:\[|\]|\{|\}|\(|\))"))
        .is_some()
    {
        return Some("bracket");
    }
    if stream
        .match_re(re!(stream r"(?:#[a-zA-Z\$][a-zA-Z0-9\$]*|#+[0-9]?)"))
        .is_some()
    {
        return Some("variableName.constant");
    }
    if stream
        .match_re(re!(stream format!(r"(?:`?)(?:{ID})(?:`(?:{ID}))*(?:`?)")))
        .is_some()
    {
        return Some("keyword");
    }
    if stream
        .match_re(re!(stream r"(?:\\|\+|\-|\*|/|,|;|\.|:|@|~|=|>|<|&|\||_|`|'|\^|\?|!|%)"))
        .is_some()
    {
        return Some("operator");
    }
    stream.next();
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
    while state.comment_level > 0 {
        let Some(next) = stream.next() else { break };
        if prev == Some('(') && next == '*' {
            state.comment_level += 1;
        }
        if prev == Some('*') && next == ')' {
            state.comment_level -= 1;
        }
        prev = Some(next);
    }
    if state.comment_level == 0 {
        state.tokenize = Tokenize::Base;
    }
    Some("comment")
}

impl Mode for Mathematica {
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
