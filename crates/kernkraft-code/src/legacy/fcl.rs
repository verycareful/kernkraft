// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! FCL (Fuzzy Control Language), ported from CodeMirror's `fcl.js`. Indentation is left out.

use super::{re, Mode, Stream};

pub(crate) struct Fcl;

#[derive(Default, Clone)]
pub(crate) struct State {
    in_comment: bool,
}

const KEYWORDS: &[&str] = &[
    "term",
    "method",
    "accu",
    "rule",
    "then",
    "is",
    "and",
    "or",
    "if",
    "default",
    "var_input",
    "var_output",
    "fuzzify",
    "defuzzify",
    "function_block",
    "ruleblock",
    "end_ruleblock",
    "end_defuzzify",
    "end_function_block",
    "end_fuzzify",
    "end_var",
];
const ATOMS: &[&str] = &["true", "false", "nan", "real", "min", "max", "cog", "cogs"];

fn is_operator(c: char) -> bool {
    "+-*&^%:=<>!|/".contains(c)
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if (ch == '/' || ch == ')') && maybe_end {
            state.in_comment = false;
            break;
        }
        maybe_end = ch == '*';
    }
    Some("comment")
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch.is_ascii_digit() || ch == '.' {
        if ch == '.' {
            stream.match_re(re!(stream r"[0-9]+([eE][\-+]?[0-9]+)?"));
        } else if ch == '0' {
            if stream.match_re(re!(stream r"[xX][0-9a-fA-F]+")).is_none() {
                stream.match_re(re!(stream r"0[0-7]+"));
            }
        } else {
            stream.match_re(re!(stream r"[0-9]*\.?[0-9]*([eE][\-+]?[0-9]+)?"));
        }
        return Some("number");
    }
    if ch == '/' || ch == '(' {
        if stream.eat_char('*') {
            state.in_comment = true;
            return comment(stream, state);
        }
        if stream.eat_char('/') {
            stream.skip_to_end();
            return Some("comment");
        }
    }
    if is_operator(ch) {
        stream.eat_while(is_operator);
        return Some("operator");
    }
    stream.eat_while(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$' || c >= '\u{a1}');
    let cur = stream.current().to_lowercase();
    if KEYWORDS.contains(&cur.as_str()) {
        Some("keyword")
    } else if ATOMS.contains(&cur.as_str()) {
        Some("atom")
    } else {
        Some("variable")
    }
}

impl Mode for Fcl {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        if state.in_comment {
            comment(stream, state)
        } else {
            base(stream, state)
        }
    }
}
