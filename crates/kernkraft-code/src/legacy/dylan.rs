// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Dylan, ported from CodeMirror's `dylan.js`.

use super::{is_word, re, Mode, Stream};

pub(crate) struct Dylan;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    String(char),
    Comment,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

const KEYWORDS: &str = " if block begin case for select when unless until while iterate profiling dynamic-bind finally exception cleanup else elseif afterwards above below by from handler in instance let local otherwise slot subclass then to keyed-by virtual ";
const DEFINITIONS: &str = " class C-subtype C-mapped-subtype interface module library macro C-struct C-union C-function C-callable-wrapper method function C-variable C-address constant variable generic domain C-pointer-type table ";
const SIGNALING: &str = " signal error cerror break check-type abort ";
const SYMBOL: &str = r"[-_a-zA-Z?!*@<>$%]+";

fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.peek()?;
    match ch {
        '\'' | '"' => {
            stream.next();
            state.tokenize = Tokenize::String(ch);
            return string(stream, state, ch);
        }
        '/' => {
            stream.next();
            if stream.eat_char('*') {
                state.tokenize = Tokenize::Comment;
                return comment(stream, state);
            } else if stream.eat_char('/') {
                stream.skip_to_end();
                return Some("comment");
            }
            stream.backup(1);
        }
        '+' | '-' | '.' | '0'..='9' => {
            if stream
                .match_re(re!(stream r"(?i)[+-]?[0-9]*\.[0-9]*([esdx][+-]?[0-9]+)?"))
                .is_some()
                || stream
                    .match_re(re!(stream r"(?i)[+-]?[0-9]+([esdx][+-]?[0-9]+)"))
                    .is_some()
                || stream.match_re(re!(stream r"[+-]?\d+")).is_some()
            {
                return Some("number");
            }
        }
        '#' => {
            stream.next();
            match stream.peek() {
                Some('"') => {
                    stream.next();
                    state.tokenize = Tokenize::String('"');
                    return string(stream, state, '"');
                }
                Some('b') => {
                    stream.next();
                    stream.eat_while(|c| c == '0' || c == '1');
                    return Some("number");
                }
                Some('x') => {
                    stream.next();
                    stream.eat_while(|c| c.is_ascii_hexdigit());
                    return Some("number");
                }
                Some('o') => {
                    stream.next();
                    stream.eat_while(|c| ('0'..='7').contains(&c));
                    return Some("number");
                }
                Some('#') => {
                    stream.next();
                    return Some("punctuation");
                }
                Some('[' | '(') => {
                    stream.next();
                    return Some("bracket");
                }
                _ => {
                    if stream
                        .match_re(re!(stream r"(?i)f|t|all-keys|include|key|next|rest"))
                        .is_some()
                    {
                        return Some("atom");
                    }
                    stream.eat_while(|c| c.is_ascii_alphabetic() || c == '-');
                    return Some("error");
                }
            }
        }
        '~' => {
            stream.next();
            if stream.eat_char('=') {
                stream.eat_char('=');
            }
            return Some("operator");
        }
        ':' => {
            stream.next();
            if stream.eat_char('=') {
                return Some("operator");
            } else if stream.eat_char(':') {
                return Some("punctuation");
            }
        }
        '[' | ']' | '(' | ')' | '{' | '}' => {
            stream.next();
            return Some("bracket");
        }
        ',' => {
            stream.next();
            return Some("punctuation");
        }
        _ => {
            if stream.match_str("end", true, false) {
                return Some("keyword");
            }
        }
    }
    if stream.match_re(re!(stream format!("{SYMBOL}:"))).is_some() {
        return Some("atom");
    }
    if stream.match_re(re!(stream format!("<{SYMBOL}>"))).is_some() {
        return Some("tag");
    }
    if stream
        .match_re(re!(stream format!(r"\*{SYMBOL}\*")))
        .is_some()
    {
        return Some("variableName.standard");
    }
    if stream
        .match_re(re!(stream format!(r"\${SYMBOL}")))
        .is_some()
    {
        return Some("variableName.constant");
    }
    if stream
        .match_re(re!(stream r"with(?:out)?-[-_a-zA-Z?!*@<>$%]+"))
        .is_some()
    {
        return Some("keyword");
    }
    if "+-*/^=<>&|".contains(ch) {
        stream.next();
        return Some("operator");
    }
    if stream.match_str("define", true, false) {
        return Some("def");
    }
    stream.eat_while(|c| is_word(c) || c == '-');
    let cur = stream.current();
    if listed(DEFINITIONS, cur) {
        return Some("def");
    }
    if listed(KEYWORDS, cur) {
        return Some("keyword");
    }
    if listed(SIGNALING, cur) {
        return Some("builtin");
    }
    if super::test(re!(plain format!("^{SYMBOL}")), cur) {
        return Some("variable");
    }
    stream.next();
    Some("variableName.standard")
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    let mut maybe_nested = false;
    let mut nested = 0;
    while let Some(ch) = stream.next() {
        if ch == '/' && maybe_end {
            if nested > 0 {
                nested -= 1;
            } else {
                state.tokenize = Tokenize::Base;
                break;
            }
        } else if ch == '*' && maybe_nested {
            nested += 1;
        }
        maybe_end = ch == '*';
        maybe_nested = ch == '/';
    }
    Some("comment")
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

impl Mode for Dylan {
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
            Tokenize::String(q) => string(stream, state, q),
            Tokenize::Comment => comment(stream, state),
        }
    }
}
