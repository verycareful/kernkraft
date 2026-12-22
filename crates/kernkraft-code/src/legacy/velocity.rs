// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Apache Velocity templates, ported from CodeMirror's `velocity.js`.

use super::{is_word, re, test, Mode, Stream};

pub(crate) struct Velocity;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    String(char),
    Comment,
    Unparsed,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    before_params: bool,
    in_params: bool,
    in_string: bool,
    last_token_was_builtin: bool,
}

const KEYWORDS: &str = " #end #else #break #stop #[[ #]] #{end} #{else} #{break} #{stop} ";
const FUNCTIONS: &str = " #if #elseif #foreach #set #include #parse #macro #define #evaluate #{if} #{elseif} #{foreach} #{set} #{include} #{parse} #{macro} #{define} #{evaluate} ";
const SPECIALS: &str = " $foreach.count $foreach.hasNext $foreach.first $foreach.last $foreach.topmost $foreach.parent.count $foreach.parent.hasNext $foreach.parent.first $foreach.parent.last $foreach.parent $velocityCount $!bodyContent $bodyContent ";

fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

fn is_operator(c: char) -> bool {
    "+-*&%=<>!?:/|".contains(c)
}

fn string(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    let mut escaped = false;
    let mut end = false;
    while let Some(next) = stream.next() {
        if next == quote && !escaped {
            end = true;
            break;
        }
        if quote == '"' && stream.peek() == Some('$') && !escaped {
            state.in_string = true;
            end = true;
            break;
        }
        escaped = !escaped && next == '\\';
    }
    if end {
        state.tokenize = Tokenize::Base;
    }
    Some("string")
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if ch == '#' && maybe_end {
            state.tokenize = Tokenize::Base;
            break;
        }
        maybe_end = ch == '*';
    }
    Some("comment")
}

fn unparsed(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = 0;
    while let Some(ch) = stream.next() {
        if ch == '#' && maybe_end == 2 {
            state.tokenize = Tokenize::Base;
            break;
        }
        if ch == ']' {
            maybe_end += 1;
        } else if ch != ' ' {
            maybe_end = 0;
        }
    }
    Some("meta")
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let before_params = state.before_params;
    state.before_params = false;
    let ch = stream.next()?;
    if ch == '\'' && !state.in_string && state.in_params {
        state.last_token_was_builtin = false;
        state.tokenize = Tokenize::String(ch);
        return string(stream, state, ch);
    }
    if ch == '"' {
        state.last_token_was_builtin = false;
        if state.in_string {
            state.in_string = false;
            return Some("string");
        } else if state.in_params {
            state.tokenize = Tokenize::String(ch);
            return string(stream, state, ch);
        }
        return None;
    }
    if "[]{}(),;.".contains(ch) {
        if ch == '(' && before_params {
            state.in_params = true;
        } else if ch == ')' {
            state.in_params = false;
            state.last_token_was_builtin = true;
        }
        return None;
    }
    if ch.is_ascii_digit() {
        state.last_token_was_builtin = false;
        stream.eat_while(|c| is_word(c) || c == '.');
        return Some("number");
    }
    if ch == '#' && stream.eat_char('*') {
        state.last_token_was_builtin = false;
        state.tokenize = Tokenize::Comment;
        return comment(stream, state);
    }
    if ch == '#' && stream.match_re(re!(stream r" *\[ *\[")).is_some() {
        state.last_token_was_builtin = false;
        state.tokenize = Tokenize::Unparsed;
        return unparsed(stream, state);
    }
    if ch == '#' && stream.eat_char('#') {
        state.last_token_was_builtin = false;
        stream.skip_to_end();
        return Some("comment");
    }
    if ch == '$' {
        stream.eat_char('!');
        stream.eat_while(|c| is_word(c) || "$_.{}-".contains(c));
        if listed(SPECIALS, stream.current()) {
            return Some("keyword");
        }
        state.last_token_was_builtin = true;
        state.before_params = true;
        return Some("builtin");
    }
    if is_operator(ch) {
        state.last_token_was_builtin = false;
        stream.eat_while(is_operator);
        return Some("operator");
    }
    stream.eat_while(|c| is_word(c) || "$_{}@".contains(c));
    let word = stream.current();
    if listed(KEYWORDS, word) {
        return Some("keyword");
    }
    if listed(FUNCTIONS, word)
        || (test(re!(plain r"(?i)^#@?[a-z0-9_]+ *$"), word)
            && stream.peek() == Some('(')
            && !listed(FUNCTIONS, &word.to_lowercase()))
    {
        state.before_params = true;
        state.last_token_was_builtin = false;
        return Some("keyword");
    }
    if state.in_string {
        state.last_token_was_builtin = false;
        return Some("string");
    }
    let before = stream
        .start
        .checked_sub(1)
        .and_then(|at| stream.string.get(at..stream.start));
    if before == Some(".") && state.last_token_was_builtin {
        return Some("builtin");
    }
    state.last_token_was_builtin = false;
    None
}

impl Mode for Velocity {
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
            Tokenize::Unparsed => unparsed(stream, state),
        }
    }
}
