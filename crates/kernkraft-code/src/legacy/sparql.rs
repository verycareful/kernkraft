// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! SPARQL, ported from CodeMirror's `sparql.js`. The bracket context only feeds indentation,
//! so it is left out.

use super::{is_space, is_word, re, test, Mode, Stream};

pub(crate) struct Sparql;

#[derive(Default, Clone)]
pub(crate) struct State {
    quote: Option<char>,
}

const OPS: &str = "str|lang|langmatches|datatype|bound|sameterm|isiri|isuri|iri|uri|bnode|count|sum|min|max|avg|sample|group_concat|rand|abs|ceil|floor|round|concat|substr|strlen|replace|ucase|lcase|encode_for_uri|contains|strstarts|strends|strbefore|strafter|year|month|day|hours|minutes|seconds|timezone|tz|now|uuid|struuid|md5|sha1|sha256|sha384|sha512|coalesce|if|strlang|strdt|isnumeric|regex|exists|isblank|isliteral|a|bind";
const KEYWORDS: &str = "base|prefix|select|distinct|reduced|construct|describe|ask|from|named|where|order|limit|offset|filter|optional|graph|by|asc|desc|as|having|undef|values|group|minus|in|not|service|silent|using|insert|delete|union|true|false|with|data|copy|to|move|add|create|drop|clear|load|into";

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

fn eat_pn_local(stream: &mut Stream) {
    stream.match_re(
        re!(stream r"(?i)(\.(?=[\w_\-\\%])|[:\w_-]|\\[-\\_~.!$&'()*+,;=/?#@%]|%[a-f\d][a-f\d])+"),
    );
}

impl Mode for Sparql {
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
        if ch == '$' || ch == '?' {
            if ch == '?' && stream.peek().is_some_and(is_space) {
                return Some("operator");
            }
            stream.match_re(re!(stream r"[A-Za-z0-9_\u{C0}-\u{D6}\u{D8}-\u{F6}\u{F8}-\u{2FF}\u{370}-\u{37D}\u{37F}-\u{1FFF}\u{200C}-\u{200D}\u{2070}-\u{218F}\u{2C00}-\u{2FEF}\u{3001}-\u{D7FF}\u{F900}-\u{FDCF}\u{FDF0}-\u{FFFD}][A-Za-z0-9_\u{B7}\u{C0}-\u{D6}\u{D8}-\u{F6}\u{F8}-\u{37D}\u{37F}-\u{1FFF}\u{200C}-\u{200D}\u{203F}-\u{2040}\u{2070}-\u{218F}\u{2C00}-\u{2FEF}\u{3001}-\u{D7FF}\u{F900}-\u{FDCF}\u{FDF0}-\u{FFFD}]*"));
            return Some("variableName.local");
        }
        if ch == '<' && !stream.peek().is_some_and(|c| is_space(c) || c == '=') {
            stream.match_re(re!(stream r"[^\s\u{a0}>]*>?"));
            return Some("atom");
        }
        if ch == '"' || ch == '\'' {
            state.quote = Some(ch);
            return literal(stream, state, ch);
        }
        if "{}(),.;[]".contains(ch) {
            return Some("bracket");
        }
        if ch == '#' {
            stream.skip_to_end();
            return Some("comment");
        }
        if "*+-<>=&|^/!?".contains(ch) {
            return Some("operator");
        }
        if ch == ':' {
            eat_pn_local(stream);
            return Some("atom");
        }
        if ch == '@' {
            stream.eat_while(|c| c.is_ascii_alphanumeric() || c == '-');
            return Some("meta");
        }
        if ch.is_ascii_alphabetic()
            && stream
                .match_re(re!(stream r"(([A-Za-z_\-0-9]|\.)*([A-Za-z_\-0-9]))?:"))
                .is_some()
        {
            eat_pn_local(stream);
            return Some("atom");
        }
        stream.eat_while(is_word);
        let word = stream.current();
        if test(re!(plain format!("(?i)^(?:{OPS})$")), word) {
            Some("builtin")
        } else if test(re!(plain format!("(?i)^(?:{KEYWORDS})$")), word) {
            Some("keyword")
        } else {
            Some("variable")
        }
    }
}
