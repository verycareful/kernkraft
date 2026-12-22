// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Haxe and HXML, ported from CodeMirror's `haxe.js`. The Haxe tokeniser is ported whole;
//! the original's statement parser on top of it, which only turns some names into
//! definitions, properties or locals, is left out, so those show as plain names.

use super::{is_word, re, Mode, Stream};

pub(crate) struct Haxe;
pub(crate) struct Hxml;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    String(char),
    Comment,
}

#[derive(Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    re_allowed: bool,
    kw_allowed: bool,
}

fn is_operator(c: char) -> bool {
    "+-*&%=<>!?|".contains(c)
}

/// A known word: its token type and style.
fn keyword(word: &str) -> Option<(&'static str, &'static str)> {
    Some(match word {
        "if" | "while" => ("keyword a", "keyword"),
        "else" | "do" | "try" => ("keyword b", "keyword"),
        "return" | "break" | "continue" | "new" | "throw" => ("keyword c", "keyword"),
        "inline" | "static" | "public" | "private" => ("attribute", "attribute"),
        "in" => ("operator", "keyword"),
        "class" | "abstract" | "enum" | "interface" | "typedef" | "extends" | "implements"
        | "dynamic" => ("typedef", "keyword"),
        "true" | "false" | "null" => ("atom", "atom"),
        "var" | "using" | "cast" | "import" | "macro" | "function" | "catch" | "untyped"
        | "callback" | "for" | "switch" | "case" | "default" | "never" | "trace" => {
            ("keyword", "keyword")
        }
        _ => return None,
    })
}

/// Reads to an unescaped `end`; whether it was found.
fn to_unescaped(stream: &mut Stream, end: char) -> bool {
    let mut escaped = false;
    while let Some(next) = stream.next() {
        if next == end && !escaped {
            return true;
        }
        escaped = !escaped && next == '\\';
    }
    false
}

/// One token: its type, as the original's `ret` sets it, and its style.
fn base(stream: &mut Stream, state: &mut State) -> (&'static str, Option<&'static str>) {
    let Some(ch) = stream.next() else {
        return ("", None);
    };
    if ch == '"' || ch == '\'' {
        state.tokenize = Tokenize::String(ch);
        return string(stream, state, ch);
    }
    if "[]{}(),;:.".contains(ch) {
        let t = match ch {
            '[' => "[",
            ']' => "]",
            '{' => "{",
            '}' => "}",
            '(' => "(",
            ')' => ")",
            ',' => ",",
            ';' => ";",
            ':' => ":",
            _ => ".",
        };
        return (t, None);
    }
    if ch == '0' && stream.eat(|c| c == 'x' || c == 'X').is_some() {
        stream.eat_while(|c| c.is_ascii_hexdigit());
        return ("number", Some("number"));
    }
    if ch.is_ascii_digit() || (ch == '-' && stream.eat(|c| c.is_ascii_digit()).is_some()) {
        stream.match_re(re!(stream r"\d*(?:\.\d*(?!\.))?(?:[eE][+\-]?\d+)?"));
        return ("number", Some("number"));
    }
    if state.re_allowed && ch == '~' && stream.eat_char('/') {
        to_unescaped(stream, '/');
        stream.eat_while(|c| "gimsu".contains(c));
        return ("regexp", Some("string.special"));
    }
    if ch == '/' {
        if stream.eat_char('*') {
            state.tokenize = Tokenize::Comment;
            return comment(stream, state);
        }
        if stream.eat_char('/') {
            stream.skip_to_end();
            return ("comment", Some("comment"));
        }
        stream.eat_while(is_operator);
        return ("operator", None);
    }
    if ch == '#' {
        stream.skip_to_end();
        return ("conditional", Some("meta"));
    }
    if ch == '@' {
        stream.eat_char(':');
        stream.eat_while(is_word);
        return ("metadata", Some("meta"));
    }
    if is_operator(ch) {
        stream.eat_while(is_operator);
        return ("operator", None);
    }
    if ch.is_ascii_uppercase() {
        stream.eat_while(|c| is_word(c) || c == '<' || c == '>');
        return ("type", Some("type"));
    }
    stream.eat_while(is_word);
    match keyword(stream.current()) {
        Some((t, style)) if state.kw_allowed => (t, Some(style)),
        _ => ("variable", Some("variable")),
    }
}

fn string(
    stream: &mut Stream,
    state: &mut State,
    quote: char,
) -> (&'static str, Option<&'static str>) {
    if to_unescaped(stream, quote) {
        state.tokenize = Tokenize::Base;
    }
    ("string", Some("string"))
}

fn comment(stream: &mut Stream, state: &mut State) -> (&'static str, Option<&'static str>) {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if ch == '/' && maybe_end {
            state.tokenize = Tokenize::Base;
            break;
        }
        maybe_end = ch == '*';
    }
    ("comment", Some("comment"))
}

impl Mode for Haxe {
    type State = State;

    fn start(&self) -> State {
        State {
            tokenize: Tokenize::Base,
            re_allowed: true,
            kw_allowed: true,
        }
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        let (t, style) = match state.tokenize {
            Tokenize::Base => base(stream, state),
            Tokenize::String(q) => string(stream, state, q),
            Tokenize::Comment => comment(stream, state),
        };
        if t == "comment" {
            return style;
        }
        state.re_allowed = t == "operator"
            || t == "keyword c"
            || matches!(t, "[" | "{" | "}" | "(" | "," | ";" | ":");
        state.kw_allowed = t != ".";
        style
    }
}

#[derive(Default, Clone)]
pub(crate) struct HxmlState {
    in_string: bool,
}

impl Mode for Hxml {
    type State = HxmlState;

    fn start(&self) -> HxmlState {
        HxmlState::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut HxmlState) -> Option<&'static str> {
        let ch = stream.peek();
        if ch == Some('#') {
            stream.skip_to_end();
            return Some("comment");
        }
        if stream.sol() && ch == Some('-') {
            let mut style = "variable-2";
            stream.eat_char('-');
            if stream.peek() == Some('-') {
                stream.eat_char('-');
                style = "keyword a";
            }
            if stream.peek() == Some('D') {
                stream.eat_char('D');
                style = "keyword c";
            }
            stream.eat_while(|c| c.is_ascii_alphabetic());
            return Some(style);
        }
        if !state.in_string && stream.peek() == Some('\'') {
            state.in_string = true;
            stream.next();
        }
        if state.in_string {
            if !stream.skip_to('\'') {
                stream.skip_to_end();
            }
            if stream.peek() == Some('\'') {
                stream.next();
                state.in_string = false;
            }
            return Some("string");
        }
        stream.next();
        None
    }
}
