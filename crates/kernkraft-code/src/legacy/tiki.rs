// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tiki wiki markup, ported from CodeMirror's `tiki.js`. The original's plugin parser on top
//! never changes a style (the token types it waits for are never produced), so it is left
//! out.

use super::{is_space, Mode, Stream};

pub(crate) struct Tiki;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Text,
    /// Inside a span that ends at `end`; `one_line` spans end with the line too.
    Block {
        style: &'static str,
        end: &'static str,
        one_line: bool,
    },
    Plugin,
    Attribute(char),
    AttributeNoQuote,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

fn block(
    stream: &mut Stream,
    state: &mut State,
    style: &'static str,
    end: &'static str,
    one_line: bool,
) -> Option<&'static str> {
    while !stream.eol() {
        if stream.match_str(end, true, false) {
            state.tokenize = Tokenize::Text;
            break;
        }
        stream.next();
    }
    if one_line {
        state.tokenize = Tokenize::Text;
    }
    Some(style)
}

fn chain_block(
    stream: &mut Stream,
    state: &mut State,
    style: &'static str,
    end: &'static str,
    one_line: bool,
) -> Option<&'static str> {
    state.tokenize = Tokenize::Block {
        style,
        end,
        one_line,
    };
    block(stream, state, style, end, one_line)
}

fn line(stream: &mut Stream, state: &mut State, style: &'static str) -> Option<&'static str> {
    stream.skip_to_end();
    state.tokenize = Tokenize::Text;
    Some(style)
}

fn text(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let sol = stream.sol();
    let ch = stream.next()?;
    match ch {
        '{' => {
            stream.eat_char('/');
            stream.eat_space();
            stream.eat_while(|c| !is_space(c) && c != '\u{a0}' && !"=\"'/?(}".contains(c));
            state.tokenize = Tokenize::Plugin;
            return Some("tag");
        }
        '_' if stream.eat_char('_') => return chain_block(stream, state, "strong", "__", true),
        '\'' if stream.eat_char('\'') => return chain_block(stream, state, "em", "''", true),
        '(' if stream.eat_char('(') => return chain_block(stream, state, "link", "))", true),
        '[' => return chain_block(stream, state, "url", "]", true),
        '|' if stream.eat_char('|') => return chain_block(stream, state, "comment", "||", false),
        '-' if stream.eat_char('=') => {
            return chain_block(stream, state, "header string", "=-", true)
        }
        '-' if stream.eat_char('-') => {
            return chain_block(stream, state, "error tw-deleted", "--", true)
        }
        '=' if stream.match_str("==", true, false) => {
            return chain_block(stream, state, "tw-underline", "===", true);
        }
        ':' if stream.eat_char(':') => return chain_block(stream, state, "comment", "::", false),
        '^' => return chain_block(stream, state, "tw-box", "^", false),
        '~' if stream.match_str("np~", true, false) => {
            return chain_block(stream, state, "meta", "~/np~", false);
        }
        _ => {}
    }
    if sol {
        match ch {
            '!' => return line(stream, state, "header string"),
            '*' | '#' | '+' => return line(stream, state, "tw-listitem bracket"),
            _ => {}
        }
    }
    None
}

fn plugin(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    let mut peek = stream.peek();
    if ch == '}' {
        state.tokenize = Tokenize::Text;
        return Some("tag");
    }
    if ch == '(' || ch == ')' {
        return Some("bracket");
    }
    if ch == '=' {
        if peek == Some('>') {
            stream.next();
            peek = stream.peek();
        }
        if !peek.is_some_and(|c| c == '\'' || c == '"') {
            state.tokenize = Tokenize::AttributeNoQuote;
        }
        return Some("operator");
    }
    if ch == '\'' || ch == '"' {
        state.tokenize = Tokenize::Attribute(ch);
        return attribute(stream, state, ch);
    }
    stream.eat_while(|c| !is_space(c) && c != '\u{a0}' && !"=\"'/?".contains(c));
    Some("keyword")
}

fn attribute(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    while !stream.eol() {
        if stream.next() == Some(quote) {
            state.tokenize = Tokenize::Plugin;
            break;
        }
    }
    Some("string")
}

fn attribute_no_quote(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    while !stream.eol() {
        let ch = stream.next();
        let peek = stream.peek();
        if ch == Some(' ') || ch == Some(',') || peek.is_some_and(|c| " )}".contains(c)) {
            state.tokenize = Tokenize::Plugin;
            break;
        }
    }
    Some("string")
}

impl Mode for Tiki {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        match state.tokenize {
            Tokenize::Text => text(stream, state),
            Tokenize::Block {
                style,
                end,
                one_line,
            } => block(stream, state, style, end, one_line),
            Tokenize::Plugin => plugin(stream, state),
            Tokenize::Attribute(q) => attribute(stream, state, q),
            Tokenize::AttributeNoQuote => attribute_no_quote(stream, state),
        }
    }
}
