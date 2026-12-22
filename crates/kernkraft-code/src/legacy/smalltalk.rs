// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Smalltalk, ported from CodeMirror's `smalltalk.js`. Indentation is left out.

use super::{is_space, is_word, re, test, Mode, Stream};

pub(crate) struct Smalltalk;

#[derive(Clone, Copy, PartialEq)]
enum Next {
    Base,
    Comment,
    String,
    Symbol,
    Temporaries,
}

#[derive(Clone)]
pub(crate) struct State {
    /// The reader of each open context, innermost last; the bottom one is `Base`.
    context: Vec<Next>,
    expect_variable: bool,
}

fn is_special(c: char) -> bool {
    "+-/\\*~<>=@%|&?!.,:;^".contains(c)
}

/// One token: its style, whether the context ends after it, and whether a variable may come
/// next.
fn base(stream: &mut Stream, state: &mut State) -> (Option<&'static str>, bool) {
    let Some(ch) = stream.next() else {
        return (None, false);
    };
    match ch {
        '"' => {
            state.context.push(Next::Comment);
            (comment(stream, state), true)
        }
        '\'' => {
            state.context.push(Next::String);
            (quoted(stream, state, Next::String), false)
        }
        '#' => {
            if stream.peek() == Some('\'') {
                stream.next();
                state.context.push(Next::Symbol);
                (quoted(stream, state, Next::Symbol), false)
            } else if stream.eat_while(|c| !is_space(c) && !".{}[]()".contains(c)) {
                (Some("string.special"), false)
            } else {
                (Some("meta"), false)
            }
        }
        '$' => {
            if stream.next() == Some('<') {
                stream.eat_while(|c| !is_space(c) && c != '>');
                stream.next();
            }
            (Some("string.special"), false)
        }
        '|' if state.expect_variable => {
            state.context.push(Next::Temporaries);
            (None, false)
        }
        '[' | ']' | '{' | '}' | '(' | ')' => (Some("bracket"), "[{(".contains(ch)),
        c if is_special(c) => {
            stream.eat_while(is_special);
            (Some("operator"), c != ';')
        }
        c if c.is_ascii_digit() => {
            stream.eat_while(is_word);
            (Some("number"), false)
        }
        c if is_word(c) => {
            stream.eat_while(is_word);
            let style = if !state.expect_variable {
                None
            } else if test(
                re!(plain r"true|false|nil|self|super|thisContext"),
                stream.current(),
            ) {
                Some("keyword")
            } else {
                Some("variable")
            };
            (style, false)
        }
        _ => (None, state.expect_variable),
    }
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    stream.eat_while(|c| c != '"');
    if stream.eat_char('"') {
        state.context.pop();
    }
    Some("comment")
}

fn quoted(stream: &mut Stream, state: &mut State, kind: Next) -> Option<&'static str> {
    stream.eat_while(|c| c != '\'');
    if stream.eat_char('\'') {
        state.context.pop();
    }
    Some(if kind == Next::String {
        "string"
    } else {
        "string.special"
    })
}

impl Mode for Smalltalk {
    type State = State;

    fn start(&self) -> State {
        State {
            context: vec![Next::Base],
            expect_variable: true,
        }
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        let (style, eos) = match state.context.last().copied().unwrap_or(Next::Base) {
            Next::Base => base(stream, state),
            Next::Comment => (comment(stream, state), true),
            Next::String => (quoted(stream, state, Next::String), false),
            Next::Symbol => (quoted(stream, state, Next::Symbol), false),
            Next::Temporaries => {
                if stream.next() == Some('|') {
                    state.context.pop();
                    (None, true)
                } else {
                    stream.eat_while(|c| c != '|');
                    (Some("variable"), false)
                }
            }
        };
        if state.context.is_empty() {
            state.context.push(Next::Base);
        }
        state.expect_variable = eos;
        style
    }
}
