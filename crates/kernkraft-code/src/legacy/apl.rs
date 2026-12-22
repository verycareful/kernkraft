// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! APL, ported from CodeMirror's `apl.js`.

use super::{is_word, Mode, Stream};

pub(crate) struct Apl;

#[derive(Default, Clone)]
pub(crate) struct State {
    func: bool,
}

/// The primitive functions; the original names each one, and all of them are in its table.
const FUNCTIONS: &str = "+−×÷⌈⌊∣⍳?⋆⍟○!⌹<≤=>≥≠≡≢∈⍷∪∩∼∨∧⍱⍲⍴,⍪⌽⊖⍉↑↓⊂⊃⌷⍋⍒⊤⊥⍕⍎⊣⊢";

impl Mode for Apl {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        let ch = stream.next()?;
        if ch == '"' || ch == '\'' {
            stream.eat_while(|c| c != ch);
            stream.next();
            return Some("string");
        }
        if "[{(]})".contains(ch) {
            return None;
        }
        if ch == '⍬' {
            return Some("atom");
        }
        if ch == '¯' || ch.is_ascii_digit() {
            state.func = false;
            stream.eat_while(|c| is_word(c) || c == '.');
            return Some("number");
        }
        if "./⌿⍀¨⍣←".contains(ch) {
            return Some("operator");
        }
        if FUNCTIONS.contains(ch) {
            state.func = true;
            return Some("variableName.function.standard");
        }
        if ch == '⍝' || ch == '#' {
            stream.skip_to_end();
            return Some("comment");
        }
        if ch == '∘' && stream.peek() == Some('.') {
            stream.next();
            return Some("variableName.function");
        }
        stream.eat_while(|c| is_word(c) || c == '$');
        Some("keyword")
    }
}
