// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! TTCN-3, ported from CodeMirror's `ttcn.js`. The context stack only feeds indentation, so
//! it is left out.

use super::{is_word, Mode, Stream};

pub(crate) struct Ttcn;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    String(char),
    Comment,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

const KEYWORDS: &str = " activate address alive all alt altstep and and4b any break case component const continue control deactivate display do else encode enumerated except exception execute extends extension external for from function goto group if import in infinity inout interleave label language length log match message mixed mod modifies module modulepar mtc noblock not not4b nowait of on optional or or4b out override param pattern port procedure record recursive rem repeat return runs select self sender set signature system template testcase to type union value valueof var variant while with xor xor4b ";
const BUILTIN: &str = " bit2hex bit2int bit2oct bit2str char2int char2oct encvalue decomp decvalue float2int float2str hex2bit hex2int hex2oct hex2str int2bit int2char int2float int2hex int2oct int2str int2unichar isbound ischosen ispresent isvalue lengthof log2str oct2bit oct2char oct2hex oct2int oct2str regexp replace rnd sizeof str2bit str2float str2hex str2int str2oct substr unichar2int unichar2char enum2int ";
const TYPES: &str = " anytype bitstring boolean char charstring default float hexstring integer objid octetstring universal verdicttype timer ";
const TIMEROPS: &str = " read running start stop timeout ";
const PORTOPS: &str =
    " call catch check clear getcall getreply halt raise receive reply send trigger ";
const CONFIGOPS: &str = " create connect disconnect done kill killed map unmap ";
const VERDICTOPS: &str = " getverdict setverdict ";
const SUTOPS: &str = " action ";
const FUNCTIONOPS: &str = " apply derefers refers ";
const VERDICTCONSTS: &str = " error fail inconc none pass ";
const BOOLEANCONSTS: &str = " true false ";
const OTHERCONSTS: &str = " null NULL omit ";
const VISIBILITYMODIFIERS: &str = " private public friend ";
const TEMPLATEMATCH: &str = " complement ifpresent subset superset permutation ";

fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

fn is_operator(c: char) -> bool {
    "+-*&@=<>!/".contains(c)
}

fn string(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    let mut escaped = false;
    let mut end = false;
    while let Some(next) = stream.next() {
        if next == quote && !escaped {
            if stream
                .peek()
                .is_some_and(|c| matches!(c.to_ascii_lowercase(), 'b' | 'h' | 'o'))
            {
                stream.next();
            }
            end = true;
            break;
        }
        escaped = !escaped && next == '\\';
    }
    // Strings may run over lines in TTCN-3, so only the closing quote ends one.
    if end {
        state.tokenize = Tokenize::Base;
    }
    let _ = escaped;
    Some("string")
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if ch == '/' && maybe_end {
            state.tokenize = Tokenize::Base;
            break;
        }
        maybe_end = ch == '*';
    }
    Some("comment")
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch == '"' || ch == '\'' {
        state.tokenize = Tokenize::String(ch);
        return string(stream, state, ch);
    }
    if "[]{}(),;\\:?.".contains(ch) {
        return Some("punctuation");
    }
    if ch == '#' {
        stream.skip_to_end();
        return Some("atom");
    }
    if ch == '%' {
        return Some("atom");
    }
    if ch.is_ascii_digit() {
        stream.eat_while(|c| is_word(c) || c == '.');
        return Some("number");
    }
    if ch == '/' {
        if stream.eat_char('*') {
            state.tokenize = Tokenize::Comment;
            return comment(stream, state);
        }
        if stream.eat_char('/') {
            stream.skip_to_end();
            return Some("comment");
        }
    }
    if is_operator(ch) {
        if ch == '@'
            && (stream.match_str("try", true, false)
                || stream.match_str("catch", true, false)
                || stream.match_str("lazy", true, false))
        {
            return Some("keyword");
        }
        stream.eat_while(is_operator);
        return Some("operator");
    }
    stream.eat_while(|c| is_word(c) || c == '$' || c >= '\u{a1}');
    let cur = stream.current();
    Some(if listed(KEYWORDS, cur) {
        "keyword"
    } else if listed(BUILTIN, cur) {
        "builtin"
    } else if [
        TIMEROPS,
        CONFIGOPS,
        VERDICTOPS,
        PORTOPS,
        SUTOPS,
        FUNCTIONOPS,
    ]
    .iter()
    .any(|l| listed(l, cur))
    {
        "def"
    } else if [VERDICTCONSTS, BOOLEANCONSTS, OTHERCONSTS]
        .iter()
        .any(|l| listed(l, cur))
    {
        "string"
    } else if listed(TYPES, cur) {
        "typeName.standard"
    } else if listed(VISIBILITYMODIFIERS, cur) {
        "modifier"
    } else if listed(TEMPLATEMATCH, cur) {
        "atom"
    } else {
        "variable"
    })
}

impl Mode for Ttcn {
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
        }
    }
}
