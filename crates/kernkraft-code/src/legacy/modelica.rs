// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Modelica, ported from CodeMirror's `modelica.js`. The nesting level only feeds
//! indentation, so it is left out.

use super::{Mode, Stream};

pub(crate) struct Modelica;

#[derive(Default, Clone, Copy, PartialEq)]
enum Tokenize {
    #[default]
    Base,
    BlockComment,
    String,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

const KEYWORDS: &str = " algorithm and annotation assert block break class connect connector constant constrainedby der discrete each else elseif elsewhen encapsulated end enumeration equation expandable extends external false final flow for function if import impure in initial inner input loop model not operator or outer output package parameter partial protected public pure record redeclare replaceable return stream then true type when while within ";
const BUILTIN: &str = " abs acos actualStream asin atan atan2 cardinality ceil cos cosh delay div edge exp floor getInstanceName homotopy inStream integer log log10 mod pre reinit rem semiLinear sign sin sinh spatialDistribution sqrt tan tanh ";
const ATOMS: &str = " Real Boolean Integer String ";

fn listed(list: &str, word: &str) -> bool {
    list.contains(&format!(" {word} "))
}

fn block_comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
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
            state.tokenize = Tokenize::Base;
            break;
        }
        escaped = !escaped && ch == '\\';
    }
    Some("string")
}

impl Mode for Modelica {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        match state.tokenize {
            Tokenize::BlockComment => return block_comment(stream, state),
            Tokenize::String => return string(stream, state),
            Tokenize::Base => {}
        }
        if stream.eat_space() {
            return None;
        }
        let ch = stream.next()?;
        if ch == '/' && stream.eat_char('/') {
            stream.skip_to_end();
            return Some("comment");
        }
        if ch == '/' && stream.eat_char('*') {
            state.tokenize = Tokenize::BlockComment;
            return block_comment(stream, state);
        }
        if let Some(next) = stream.peek() {
            let pair: String = [ch, next].iter().collect();
            if matches!(
                pair.as_str(),
                ":=" | "<=" | ">=" | "==" | "<>" | ".+" | ".-" | ".*" | "./" | ".^"
            ) {
                stream.next();
                return Some("operator");
            }
        }
        if ";=(:),{}.*<>+-/^[]".contains(ch) {
            return Some("operator");
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            stream.eat_while(|c| c.is_ascii_alphanumeric() || c == '_');
            let cur = stream.current();
            return Some(if listed(KEYWORDS, cur) {
                "keyword"
            } else if listed(BUILTIN, cur) {
                "builtin"
            } else if listed(ATOMS, cur) {
                "atom"
            } else {
                "variable"
            });
        }
        if ch == '\'' && stream.peek().is_some_and(|c| c != '\'') {
            stream.eat_while(|c| c != '\'');
            return Some(if stream.eat_char('\'') {
                "variable"
            } else {
                "error"
            });
        }
        if ch == '"' {
            state.tokenize = Tokenize::String;
            return string(stream, state);
        }
        if ch.is_ascii_digit() {
            stream.eat_while(|c| c.is_ascii_digit());
            if stream.eat_char('.') {
                stream.eat_while(|c| c.is_ascii_digit());
            }
            if stream.eat_char('e') || stream.eat_char('E') {
                if !stream.eat_char('-') {
                    stream.eat_char('+');
                }
                stream.eat_while(|c| c.is_ascii_digit());
            }
            return Some("number");
        }
        Some("error")
    }
}
