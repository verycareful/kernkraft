// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Z80 assembly, ported from CodeMirror's `z80.js` (the plain Z80 variant).

use super::{is_word, re, test, Mode, Stream};

pub(crate) struct Z80;

#[derive(Default, Clone)]
pub(crate) struct State {
    context: u8,
}

impl Mode for Z80 {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.column() == 0 {
            state.context = 0;
        }
        if stream.eat_space() {
            return None;
        }
        if stream.eat_while(is_word) {
            let w = stream.current();
            if stream.indentation() > 0 {
                let variables1 = re!(plain r"(?i)^(af?|bc?|c|de?|e|hl?|l|i[xy]?|r|sp)\b");
                let variables2 = re!(plain r"(?i)^(n?[zc]|p[oe]?|m)\b");
                let keywords1 = re!(plain r"(?i)^(exx?|(ld|cp|in)([di]r?)?|pop|push|ad[cd]|cpl|daa|dec|inc|neg|sbc|sub|and|bit|[cs]cf|x?or|res|set|r[lr]c?a?|r[lr]d|s[lr]a|srl|djnz|nop|rst|[de]i|halt|im|ot[di]r|out[di]?)\b");
                let keywords2 = re!(plain r"(?i)^(call|j[pr]|ret[in]?|b_?(call|jump))\b");
                let numbers = re!(plain r"(?i)^([\da-f]+h|[0-7]+o|[01]+b|\d+d?)\b");
                let errors = re!(plain r"(?i)^([hl][xy]|i[xy][hl]|slia|sll)\b");
                if (state.context == 1 || state.context == 4) && test(variables1, w) {
                    state.context = 4;
                    return Some("variable");
                }
                if state.context == 2 && test(variables2, w) {
                    state.context = 4;
                    return Some("variableName.special");
                }
                if test(keywords1, w) {
                    state.context = 1;
                    return Some("keyword");
                }
                if test(keywords2, w) {
                    state.context = 2;
                    return Some("keyword");
                }
                if state.context == 4 && test(numbers, w) {
                    return Some("number");
                }
                if test(errors, w) {
                    return Some("error");
                }
            } else if stream
                .match_re(re!(stream r"(?i)([\da-f]+h|[0-7]+o|[01]+b|\d+d?)\b"))
                .is_some()
            {
                return Some("number");
            }
            return None;
        }
        if stream.eat_char(';') {
            stream.skip_to_end();
            return Some("comment");
        }
        if stream.eat_char('"') {
            while let Some(w) = stream.next() {
                if w == '"' {
                    break;
                }
                if w == '\\' {
                    stream.next();
                }
            }
            return Some("string");
        }
        if stream.eat_char('\'') {
            if stream.match_re(re!(stream r"\\?.'")).is_some() {
                return Some("number");
            }
            return None;
        }
        if stream.eat_char('.') || (stream.sol() && stream.eat_char('#')) {
            state.context = 5;
            if stream.eat_while(is_word) {
                return Some("def");
            }
            return None;
        }
        if stream.eat_char('$') {
            if stream.eat_while(|c| c.is_ascii_hexdigit()) {
                return Some("number");
            }
            return None;
        }
        if stream.eat_char('%') {
            if stream.eat_while(|c| c == '0' || c == '1') {
                return Some("number");
            }
            return None;
        }
        stream.next();
        None
    }
}
