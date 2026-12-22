// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Brainfuck, ported from CodeMirror's `brainfuck.js`: the eight commands, and everything
//! else on a line after a non-command character is a comment.

use super::{Mode, Stream};

pub(crate) struct Brainfuck;

#[derive(Default, Clone)]
pub(crate) struct State {
    comment_line: bool,
}

impl Mode for Brainfuck {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        if stream.sol() {
            state.comment_line = false;
        }
        let ch = stream.next()?;
        let style = if "><+-.,[]".contains(ch) {
            if state.comment_line {
                Some("comment")
            } else {
                match ch {
                    '[' | ']' => Some("bracket"),
                    '+' | '-' => Some("keyword"),
                    '<' | '>' => Some("atom"),
                    _ => Some("def"),
                }
            }
        } else {
            state.comment_line = true;
            Some("comment")
        };
        if stream.eol() {
            state.comment_line = false;
        }
        style
    }
}
