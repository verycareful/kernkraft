// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! TiddlyWiki (classic markup), ported from CodeMirror's `tiddlywiki.js`.

use super::{is_word, re, Mode, Stream};

pub(crate) struct TiddlyWiki;

#[derive(Default, Clone, Copy, PartialEq)]
enum Tokenize {
    #[default]
    Base,
    Comment,
    Strong,
    Code,
    Em,
    Underline,
    Strike,
    Macro,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    /// The code started as a `{{{` block on its own line, not inline.
    block: bool,
}

const MACROS: &str = " allTags closeAll list newJournal newTiddler permaview saveChanges search slider tabs tag tagging tags tiddler timeline today version option with filter ";

fn run(stream: &mut Stream, state: &mut State, which: Tokenize) -> Option<&'static str> {
    match which {
        Tokenize::Base => base(stream, state),
        Tokenize::Comment => until_pair(stream, state, '%', '/', "comment"),
        Tokenize::Strong => until_pair(stream, state, '\'', '\'', "strong"),
        Tokenize::Code => code(stream, state),
        Tokenize::Em => until_pair(stream, state, '/', '/', "emphasis"),
        Tokenize::Underline => until_pair(stream, state, '_', '_', "link"),
        Tokenize::Strike => until_pair(stream, state, '-', '-', "deleted"),
        Tokenize::Macro => macro_(stream, state),
    }
}

fn chain(stream: &mut Stream, state: &mut State, to: Tokenize) -> Option<&'static str> {
    state.tokenize = to;
    run(stream, state, to)
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let sol = stream.sol();
    let ch = stream.peek()?;
    state.block = false;
    if sol && "</*{}-".contains(ch) {
        if stream.match_re(re!(stream r"\{\{\{$")).is_some() {
            state.block = true;
            return chain(stream, state, Tokenize::Code);
        }
        if stream.match_re(re!(stream r"<<<$")).is_some() {
            return Some("quote");
        }
        if stream.match_re(re!(stream r"/\*\*\*$")).is_some()
            || stream.match_re(re!(stream r"\*\*\*/$")).is_some()
            || stream.match_re(re!(stream r"//\{\{\{$")).is_some()
            || stream.match_re(re!(stream r"//\}\}\}$")).is_some()
            || stream.match_re(re!(stream r"<!--\{\{\{-->$")).is_some()
            || stream.match_re(re!(stream r"<!--\}\}\}-->$")).is_some()
        {
            return Some("comment");
        }
        if stream.match_re(re!(stream r"\-\-\-\-+$")).is_some() {
            return Some("hr");
        }
    }
    stream.next();
    if sol && "/*!#;:>|".contains(ch) {
        match ch {
            '!' => {
                stream.skip_to_end();
                return Some("header");
            }
            '*' | '#' | ';' | ':' => {
                stream.eat_while(|c| c == ch);
                return Some("comment");
            }
            '>' => {
                stream.eat_while(|c| c == '>');
                return Some("quote");
            }
            '|' => return Some("header"),
            _ => {}
        }
    }
    if ch == '{' && stream.match_str("{{", true, false) {
        return chain(stream, state, Tokenize::Code);
    }
    if (ch == 'h' || ch == 'H' || ch == 'f' || ch == 'F')
        && stream.peek().is_some_and(|c| "tiTI".contains(c))
        && stream
            .match_re(re!(stream r"(?i)\b(ttps?|tp|ile)://[\-A-Z0-9+&@#/%?=~_|$!:,.;]*[A-Z0-9+&@#/%=~_|$]"))
            .is_some()
    {
        return Some("link");
    }
    if ch == '"' {
        return Some("string");
    }
    if ch == '~' {
        return None;
    }
    if (ch == '[' || ch == ']') && stream.eat_char(ch) {
        return None;
    }
    if ch == '@' {
        stream.eat_while(|c| is_word(c) || c == '-');
        return Some("link");
    }
    if ch.is_ascii_digit() {
        stream.eat_while(|c| c.is_ascii_digit());
        return Some("number");
    }
    if ch == '/' {
        if stream.eat_char('%') {
            return chain(stream, state, Tokenize::Comment);
        } else if stream.eat_char('/') {
            return chain(stream, state, Tokenize::Em);
        }
    }
    if ch == '_' && stream.eat_char('_') {
        return chain(stream, state, Tokenize::Underline);
    }
    if ch == '-' && stream.eat_char('-') {
        if stream.peek() != Some(' ') {
            return chain(stream, state, Tokenize::Strike);
        }
        return None;
    }
    if ch == '\'' && stream.eat_char('\'') {
        return chain(stream, state, Tokenize::Strong);
    }
    if ch == '<' && stream.eat_char('<') {
        return chain(stream, state, Tokenize::Macro);
    }
    stream.eat_while(|c| is_word(c) || c == '$');
    None
}

/// Reads to the pair `first` then `last`, then goes back to the base reader.
fn until_pair(
    stream: &mut Stream,
    state: &mut State,
    first: char,
    last: char,
    style: &'static str,
) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if ch == last && maybe_end {
            state.tokenize = Tokenize::Base;
            break;
        }
        maybe_end = ch == first;
    }
    Some(style)
}

fn code(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let block = state.block;
    if block && !stream.current().is_empty() {
        return Some("comment");
    }
    if !block && stream.match_re(re!(stream r".*?\}\}\}")).is_some() {
        state.tokenize = Tokenize::Base;
        return Some("comment");
    }
    if block && stream.sol() && stream.match_re(re!(stream r"\}\}\}$")).is_some() {
        state.tokenize = Tokenize::Base;
        return Some("comment");
    }
    stream.next();
    Some("comment")
}

fn macro_(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if stream.current() == "<<" {
        return Some("meta");
    }
    let Some(ch) = stream.next() else {
        state.tokenize = Tokenize::Base;
        return None;
    };
    if ch == '>' && stream.peek() == Some('>') {
        stream.next();
        state.tokenize = Tokenize::Base;
        return Some("meta");
    }
    stream.eat_while(|c| is_word(c) || c == '$');
    let cur = stream.current();
    (!cur.is_empty() && MACROS.contains(&format!(" {cur} "))).then_some("keyword")
}

impl Mode for TiddlyWiki {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        run(stream, state, state.tokenize)
    }
}
