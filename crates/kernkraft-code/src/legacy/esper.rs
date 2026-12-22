// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Esper EPL, ported from CodeMirror's `sql.js` with the original's Esper settings. The
//! context stack only feeds indentation, so it is left out.

use super::{is_word, re, Mode, Stream};

pub(crate) struct Esper;

const KEYWORDS: &str = " alter and as asc between by count create delete desc distinct drop from group having in insert into is join like not on or order select set table union update values where limit after all and as at asc avedev avg between by case cast coalesce count create current_timestamp day days delete define desc distinct else end escape events every exists false first from full group having hour hours in inner insert instanceof into irstream is istream join last lastweekday left limit like max match_recognize matches median measures metadatasql min minute minutes msec millisecond milliseconds not null offset on or order outer output partition pattern prev prior regexp retain-union retain-intersection right rstream sec second seconds select set some snapshot sql stddev sum then true unidirectional until update variable weekday when where window ";

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    Literal(char),
    Comment(u32),
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

fn is_operator(c: char) -> bool {
    "*+-%<>!=&|^/#@?~".contains(c)
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if (ch == '0' && stream.match_re(re!(stream r"[xX][0-9a-fA-F]+")).is_some())
        || ((ch == 'x' || ch == 'X') && stream.match_re(re!(stream r"'[0-9a-fA-F]*'")).is_some())
        || ((ch == 'b' || ch == 'B') && stream.match_re(re!(stream r"'[01]+'")).is_some())
        || (ch == '0' && stream.match_re(re!(stream r"b[01]*")).is_some())
    {
        return Some("number");
    }
    if ch.is_ascii_digit() {
        stream.match_re(re!(stream r"[0-9]*(\.[0-9]+)?([eE][-+]?[0-9]+)?"));
        stream.match_re(re!(stream r"\.(?!\.)"));
        return Some("number");
    }
    if ch == '?' && (stream.eat_space() || stream.eol() || stream.eat_char(';')) {
        return Some("macroName");
    }
    if ch == '\'' {
        state.tokenize = Tokenize::Literal(ch);
        return literal(stream, state, ch);
    }
    if ch == '-' && stream.eat_char('-') {
        stream.skip_to_end();
        return Some("comment");
    }
    if ch == '/' && stream.eat_char('*') {
        state.tokenize = Tokenize::Comment(1);
        return comment(stream, state, 1);
    }
    if ch == '.' {
        if stream
            .match_re(re!(stream r"(?i)(?:\d+(?:e[+-]?\d+)?)"))
            .is_some()
        {
            return Some("number");
        }
        if stream.match_re(re!(stream r"\.+")).is_some() {
            return None;
        }
        return None;
    }
    if is_operator(ch) {
        stream.eat_while(is_operator);
        return Some("operator");
    }
    if "{}()[]".contains(ch) {
        return Some("bracket");
    }
    if ";.,:".contains(ch) {
        stream.eat_while(|c| ";.,:".contains(c));
        return Some("punctuation");
    }
    stream.eat_while(is_word);
    let word = stream.current().to_lowercase();
    if word == "time"
        && (stream.match_re(re!(stream r"( )+'[^']*'")).is_some()
            || stream.match_re(re!(stream r#"( )+"[^"]*""#)).is_some())
    {
        return Some("number");
    }
    if matches!(word.as_str(), "false" | "true" | "null") {
        return Some("atom");
    }
    if KEYWORDS.contains(&format!(" {word} ")) {
        return Some("keyword");
    }
    if word == "source" {
        return Some("builtin");
    }
    None
}

fn literal(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    let mut escaped = false;
    while let Some(ch) = stream.next() {
        if ch == quote && !escaped {
            state.tokenize = Tokenize::Base;
            break;
        }
        escaped = !escaped && ch == '\\';
    }
    Some("string")
}

fn comment(stream: &mut Stream, state: &mut State, depth: u32) -> Option<&'static str> {
    match stream.match_re(re!(stream r".*?(/\*|\*/)")) {
        None => stream.skip_to_end(),
        Some(m) => {
            state.tokenize = match m.get(1).map(|g| g.as_str()) {
                Some("/*") => Tokenize::Comment(depth + 1),
                _ if depth > 1 => Tokenize::Comment(depth - 1),
                _ => Tokenize::Base,
            };
        }
    }
    Some("comment")
}

impl Mode for Esper {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        match state.tokenize {
            Tokenize::Base => {
                if stream.eat_space() {
                    return None;
                }
                base(stream, state)
            }
            Tokenize::Literal(q) => literal(stream, state, q),
            Tokenize::Comment(depth) => comment(stream, state, depth),
        }
    }
}
