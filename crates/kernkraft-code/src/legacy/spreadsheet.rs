// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Spreadsheet formulas, ported from CodeMirror's `spreadsheet.js`.

use super::{re, Mode, Stream};

pub(crate) struct Spreadsheet;

#[derive(Clone, Copy, PartialEq)]
enum Inside {
    String,
    CharacterClass,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    string_type: Option<char>,
    stack: Vec<Inside>,
}

impl Mode for Spreadsheet {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if state.stack.is_empty() {
            if let Some(q @ ('"' | '\'')) = stream.peek() {
                state.string_type = Some(q);
                stream.next();
                state.stack.push(Inside::String);
            }
        }
        match state.stack.last() {
            Some(Inside::String) => {
                while state.stack.last() == Some(&Inside::String) && !stream.eol() {
                    if stream.peek() == state.string_type {
                        stream.next();
                        state.stack.pop();
                    } else if stream.peek() == Some('\\') {
                        stream.next();
                        stream.next();
                    } else {
                        stream.match_re(re!(stream r#".[^\\"']*"#));
                    }
                }
                return Some("string");
            }
            Some(Inside::CharacterClass) => {
                while state.stack.last() == Some(&Inside::CharacterClass) && !stream.eol() {
                    if stream.match_re(re!(stream r"[^\]\\]+")).is_none()
                        && stream.match_re(re!(stream r"\\.")).is_none()
                    {
                        state.stack.pop();
                    }
                }
                return Some("operator");
            }
            None => {}
        }
        let peek = stream.peek();
        match peek {
            Some('[') => {
                stream.next();
                state.stack.push(Inside::CharacterClass);
                return Some("bracket");
            }
            Some(':') => {
                stream.next();
                return Some("operator");
            }
            Some('\\') => {
                if stream.match_re(re!(stream r"\\[a-z]+")).is_some() {
                    return Some("string.special");
                }
                stream.next();
                return Some("atom");
            }
            Some('.' | ',' | ';' | '*' | '-' | '+' | '^' | '<' | '/' | '=') => {
                stream.next();
                return Some("atom");
            }
            Some('$') => {
                stream.next();
                return Some("builtin");
            }
            _ => {}
        }
        if stream.match_re(re!(stream r"\d+")).is_some() {
            if stream.match_re(re!(stream r"\w+")).is_some() {
                return Some("error");
            }
            return Some("number");
        }
        if stream.match_re(re!(stream r"[a-zA-Z_]\w*")).is_some() {
            if stream.looking_at(re!(stream r"(?=[(.])")) {
                return Some("keyword");
            }
            return Some("variable");
        }
        if peek.is_some_and(|c| "[](){}".contains(c)) {
            stream.next();
            return Some("bracket");
        }
        if !stream.eat_space() {
            stream.next();
        }
        None
    }
}
