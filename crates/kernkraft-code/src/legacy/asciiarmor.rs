// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! PGP ASCII armour, ported from CodeMirror's `asciiarmor.js`: the BEGIN and END lines,
//! the headers, and the base64 body.

use super::{is_space, re, Mode, Stream};

pub(crate) struct AsciiArmor;

#[derive(Default, PartialEq, Clone)]
enum Part {
    #[default]
    Top,
    Headers,
    Header,
    Body,
    End,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    part: Part,
    kind: Option<String>,
}

/// Skips the rest of the line; an error if any of it is not white space.
fn error_if_not_empty(stream: &mut Stream) -> Option<&'static str> {
    let non_space = stream.rest().chars().any(|c| !is_space(c));
    stream.skip_to_end();
    non_space.then_some("error")
}

impl Mode for AsciiArmor {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        match state.part {
            Part::Top => {
                if stream.sol() {
                    if let Some(m) = stream.match_re(re!(stream r"-----BEGIN (.*)?-----\s*$")) {
                        state.part = Part::Headers;
                        state.kind = m.get(1).map(|g| g.as_str().to_string());
                        return Some("tag");
                    }
                }
                error_if_not_empty(stream)
            }
            Part::Headers => {
                if stream.sol() && stream.match_re(re!(stream r"\w+:")).is_some() {
                    state.part = Part::Header;
                    Some("atom")
                } else {
                    let result = error_if_not_empty(stream);
                    if result.is_some() {
                        state.part = Part::Body;
                    }
                    result
                }
            }
            Part::Header => {
                stream.skip_to_end();
                state.part = Part::Headers;
                Some("string")
            }
            Part::Body => {
                if stream.sol() {
                    if let Some(m) = stream.match_re(re!(stream r"-----END (.*)?-----\s*$")) {
                        if m.get(1).map(|g| g.as_str()) != state.kind.as_deref() {
                            return Some("error");
                        }
                        state.part = Part::End;
                        return Some("tag");
                    }
                }
                if stream.eat_while(|c| c.is_ascii_alphanumeric() || "+/=".contains(c)) {
                    None
                } else {
                    stream.next();
                    Some("error")
                }
            }
            Part::End => error_if_not_empty(stream),
        }
    }

    fn blank_line(&self, state: &mut State) {
        if state.part == Part::Headers {
            state.part = Part::Body;
        }
    }
}
