// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! q (kdb+), ported from CodeMirror's `q.js`. The original's bracket context only feeds
//! indentation, so it is left out.

use super::{is_space, re, test, Mode, Stream};

pub(crate) struct Q;

#[derive(Default, Clone, Copy, PartialEq)]
enum Tokenize {
    #[default]
    Base,
    LineComment,
    BlockComment,
    CommentToEnd,
    String,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

const KEYWORDS: &str = "abs|acos|aj|aj0|all|and|any|asc|asin|asof|atan|attr|avg|avgs|bin|by|ceiling|cols|cor|cos|count|cov|cross|csv|cut|delete|deltas|desc|dev|differ|distinct|div|do|each|ej|enlist|eval|except|exec|exit|exp|fby|fills|first|fkeys|flip|floor|from|get|getenv|group|gtime|hclose|hcount|hdel|hopen|hsym|iasc|idesc|if|ij|in|insert|inter|inv|key|keys|last|like|list|lj|load|log|lower|lsq|ltime|ltrim|mavg|max|maxs|mcount|md5|mdev|med|meta|min|mins|mmax|mmin|mmu|mod|msum|neg|next|not|null|or|over|parse|peach|pj|plist|prd|prds|prev|prior|rand|rank|ratios|raze|read0|read1|reciprocal|reverse|rload|rotate|rsave|rtrim|save|scan|select|set|setenv|show|signum|sin|sqrt|ss|ssr|string|sublist|sum|sums|sv|system|tables|tan|til|trim|txf|type|uj|ungroup|union|update|upper|upsert|value|var|view|views|vs|wavg|where|while|within|wj|wj1|wsum|xasc|xbar|xcol|xcols|xdesc|xexp|xgroup|xkey|xlog|xprev|xrank";

/// A character that may follow a number.
fn ends_number(c: char) -> bool {
    "|/&^!+:\\-*%$=~#;@><,?_'\"[(])}{".contains(c) || is_space(c)
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let sol = stream.sol();
    let c = stream.next()?;
    if sol {
        if c == '/' {
            state.tokenize = Tokenize::LineComment;
            return line_comment(stream, state);
        } else if c == '\\' {
            if stream.eol() || stream.peek().is_some_and(is_space) {
                stream.skip_to_end();
                if test(re!(plain r"^\\\s*$"), stream.current()) {
                    state.tokenize = Tokenize::CommentToEnd;
                    stream.skip_to_end();
                    return Some("comment");
                }
                state.tokenize = Tokenize::Base;
                return Some("comment");
            }
            state.tokenize = Tokenize::Base;
            return Some("builtin");
        }
    }
    if is_space(c) {
        if stream.peek() == Some('/') {
            stream.skip_to_end();
            return Some("comment");
        }
        return None;
    }
    if c == '"' {
        state.tokenize = Tokenize::String;
        return string(stream, state);
    }
    if c == '`' {
        stream.eat_while(|c| c.is_ascii_alphanumeric() || "_:/.".contains(c));
        return Some("macroName");
    }
    if (c == '.' && stream.peek().is_some_and(|p| p.is_ascii_digit())) || c.is_ascii_digit() {
        stream.backup(1);
        let t = if stream
            .match_re(
                re!(stream r"\d{4}\.\d{2}(m|\.\d{2}([DT](\d{2}(:\d{2}(:\d{2}(\.\d{1,9})?)?)?)?)?)"),
            )
            .is_some()
            || stream
                .match_re(re!(stream r"\d+D(\d{2}(:\d{2}(:\d{2}(\.\d{1,9})?)?)?)"))
                .is_some()
            || stream
                .match_re(re!(stream r"\d{2}:\d{2}(:\d{2}(\.\d{1,9})?)?"))
                .is_some()
            || stream.match_re(re!(stream r"\d+[ptuv]{1}")).is_some()
        {
            Some("temporal")
        } else if stream.match_re(re!(stream r"0[NwW]{1}")).is_some()
            || stream.match_re(re!(stream r"0x[\da-fA-F]*")).is_some()
            || stream.match_re(re!(stream r"[01]+[b]{1}")).is_some()
            || stream.match_re(re!(stream r"\d+[chijn]{1}")).is_some()
            || stream
                .match_re(re!(stream r"-?\d*(\.\d*)?(e[+\-]?\d+)?(e|f)?"))
                .is_some()
        {
            Some("number")
        } else {
            None
        };
        if t.is_some() && stream.peek().is_none_or(ends_number) {
            return t;
        }
        stream.next();
        return Some("error");
    }
    if c.is_ascii_alphabetic() || c == '.' {
        stream.eat_while(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
        let keywords = re!(plain & format!("^({KEYWORDS})$"));
        return Some(if test(keywords, stream.current()) {
            "keyword"
        } else {
            "variable"
        });
    }
    if "|/&^!+:\\-*%$=~#;@><.,?_'{}()[]".contains(c) {
        return None;
    }
    Some("error")
}

fn line_comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    stream.skip_to_end();
    if test(re!(plain r"^/\s*$"), stream.current()) {
        state.tokenize = Tokenize::BlockComment;
    } else {
        state.tokenize = Tokenize::Base;
    }
    Some("comment")
}

fn block_comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let f = stream.sol() && stream.peek() == Some('\\');
    stream.skip_to_end();
    if f && test(re!(plain r"^\\\s*$"), stream.current()) {
        state.tokenize = Tokenize::Base;
    }
    Some("comment")
}

fn string(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut escaped = false;
    while let Some(next) = stream.next() {
        if next == '"' && !escaped {
            state.tokenize = Tokenize::Base;
            break;
        }
        escaped = !escaped && next == '\\';
    }
    Some("string")
}

impl Mode for Q {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        match state.tokenize {
            Tokenize::Base => base(stream, state),
            Tokenize::LineComment => line_comment(stream, state),
            Tokenize::BlockComment => block_comment(stream, state),
            Tokenize::CommentToEnd => {
                stream.skip_to_end();
                Some("comment")
            }
            Tokenize::String => string(stream, state),
        }
    }
}
