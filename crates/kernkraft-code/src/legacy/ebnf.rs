// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! EBNF, ported from CodeMirror's `ebnf.js`.

use super::{re, Mode, Stream};

pub(crate) struct Ebnf;

#[derive(Clone, Copy, PartialEq)]
enum Inside {
    Comment,
    String,
    CharacterClass,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    string_type: Option<char>,
    /// The comment closes with `*)` rather than `*/`.
    paren_comment: bool,
    stack: Vec<Inside>,
}

impl Mode for Ebnf {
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
            } else if stream.match_str("/*", true, false) {
                state.stack.push(Inside::Comment);
                state.paren_comment = false;
            } else if stream.match_str("(*", true, false) {
                state.stack.push(Inside::Comment);
                state.paren_comment = true;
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
                // The original's `lhs` is never cleared, so strings show as properties.
                return Some("property");
            }
            Some(Inside::Comment) => {
                while state.stack.last() == Some(&Inside::Comment) && !stream.eol() {
                    let close = if state.paren_comment { "*)" } else { "*/" };
                    if stream.match_str(close, true, false) {
                        state.stack.pop();
                    } else {
                        stream.match_re(re!(stream r"(?s:.)[^*]*"));
                    }
                }
                return Some("comment");
            }
            Some(Inside::CharacterClass) => {
                while state.stack.last() == Some(&Inside::CharacterClass) && !stream.eol() {
                    if stream.match_re(re!(stream r"[^\]\\]+")).is_none()
                        && !stream.match_str(".", true, false)
                    {
                        state.stack.pop();
                    }
                }
                return Some("operator");
            }
            None => {}
        }
        let peek = stream.peek();
        // The original's `switch` falls through from one case to the next; `level` says where
        // it starts.
        let level = match peek {
            Some('[') => {
                stream.next();
                state.stack.push(Inside::CharacterClass);
                return Some("bracket");
            }
            Some(':' | '|' | ';') => {
                stream.next();
                return Some("operator");
            }
            Some('%') => {
                if stream.match_str("%%", true, false) {
                    return Some("header");
                } else if stream.match_re(re!(stream r"[%][A-Za-z]+")).is_some() {
                    return Some("keyword");
                } else if stream.match_re(re!(stream r"[%][}]")).is_some() {
                    return Some("bracket");
                }
                0
            }
            Some('/') => 1,
            Some('\\') => 2,
            Some('.') => 3,
            Some('*' | '-' | '+' | '^') => 4,
            Some('$') => 5,
            Some('<') => 6,
            _ => 0,
        };
        if level == 1 && stream.match_re(re!(stream r"[/][A-Za-z]+")).is_some() {
            return Some("keyword");
        }
        if (1..=2).contains(&level) && stream.match_re(re!(stream r"[\]\[a-z]+")).is_some() {
            return Some("string.special");
        }
        if (1..=3).contains(&level) && stream.match_str(".", true, false) {
            return Some("atom");
        }
        if (1..=4).contains(&level) {
            if let Some(p) = peek {
                let mut buf = [0; 4];
                if stream.match_str(p.encode_utf8(&mut buf), true, false) {
                    return Some("atom");
                }
            }
        }
        if (1..=5).contains(&level) {
            if stream.match_str("$$", true, false) {
                return Some("builtin");
            } else if stream.match_re(re!(stream r"[$][0-9]+")).is_some() {
                return Some("variableName.special");
            }
        }
        if (1..=6).contains(&level) && stream.match_re(re!(stream r"<<[a-zA-Z_]+>>")).is_some() {
            return Some("builtin");
        }
        if stream.match_str("//", true, false) {
            stream.skip_to_end();
            return Some("comment");
        }
        if stream.match_str("return", true, false) {
            return Some("operator");
        }
        if stream
            .match_re(re!(stream r"[a-zA-Z_][a-zA-Z0-9_]*"))
            .is_some()
        {
            if stream.looking_at(re!(stream r"(?=[(.])")) {
                return Some("variable");
            } else if stream.looking_at(re!(stream r"(?=[\s\n]*[:=])")) {
                return Some("def");
            }
            return Some("variableName.special");
        }
        if stream.peek().is_some_and(|c| "[]()".contains(c)) {
            stream.next();
            return Some("bracket");
        }
        if !stream.eat_space() {
            stream.next();
        }
        None
    }
}
