// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Oz, ported from CodeMirror's `oz.js`. Indentation is left out.

use super::{is_word, re, Mode, Stream};

pub(crate) struct Oz;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    FunProc,
    Class,
    Meth,
    Comment,
    String(char),
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    has_passed_first_stage: bool,
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if stream.eat_space() {
        return None;
    }
    if stream.match_re(re!(stream r"[{}]")).is_some() {
        return Some("bracket");
    }
    if stream.match_str("[]", true, false) {
        return Some("keyword");
    }
    if stream
        .match_re(re!(stream r"(:::)|(\.\.\.)|(=<:)|(>=:)"))
        .is_some()
        || stream
            .match_re(
                re!(stream r"(<-)|(:=)|(=<)|(>=)|(<=)|(<:)|(>:)|(=:)|(\\=)|(\\=:)|(!!)|(==)|(::)"),
            )
            .is_some()
    {
        return Some("operator");
    }
    if stream
        .match_re(re!(stream r"((true)|(false)|(nil)|(unit))\b"))
        .is_some()
    {
        return Some("atom");
    }
    let opening = r"((local)|(proc)|(fun)|(case)|(class)|(if)|(cond)|(or)|(dis)|(choice)|(not)|(thread)|(try)|(raise)|(lock)|(for)|(suchthat)|(meth)|(functor))\b";
    if let Some(m) = stream.match_re(re!(stream opening)) {
        match m.get(0).map(|g| g.as_str()) {
            Some("proc" | "fun") => state.tokenize = Tokenize::FunProc,
            Some("class") => state.tokenize = Tokenize::Class,
            Some("meth") => state.tokenize = Tokenize::Meth,
            _ => {}
        }
        return Some("keyword");
    }
    let middle = r"((in)|(then)|(else)|(of)|(elseof)|(elsecase)|(elseif)|(catch)|(finally)|(with)|(require)|(prepare)|(import)|(export)|(define)|(do))\b";
    let common = r"((andthen)|(at)|(attr)|(declare)|(feat)|(from)|(lex)|(mod)|(div)|(mode)|(orelse)|(parser)|(prod)|(prop)|(scanner)|(self)|(syn)|(token))\b";
    if stream.match_re(re!(stream middle)).is_some()
        || stream.match_re(re!(stream common)).is_some()
        || stream.match_re(re!(stream r"((end))\b")).is_some()
    {
        return Some("keyword");
    }
    let ch = stream.next()?;
    if ch == '"' || ch == '\'' {
        state.tokenize = Tokenize::String(ch);
        return string(stream, state, ch);
    }
    if ch == '~' || ch.is_ascii_digit() {
        let number = r"[0-9]*(\.[0-9]+)?([eE][~+]?[0-9]+)?";
        if ch == '~' {
            if !stream.peek().is_some_and(|c| c.is_ascii_digit()) {
                return None;
            }
            let zero = stream.next() == Some('0');
            if (zero && stream.match_re(re!(stream r"[xX][0-9a-fA-F]+")).is_some())
                || stream.match_re(re!(stream number)).is_some()
            {
                return Some("number");
            }
        }
        if (ch == '0' && stream.match_re(re!(stream r"[xX][0-9a-fA-F]+")).is_some())
            || stream.match_re(re!(stream number)).is_some()
        {
            return Some("number");
        }
        return None;
    }
    if ch == '%' {
        stream.skip_to_end();
        return Some("comment");
    }
    if ch == '/' && stream.eat_char('*') {
        state.tokenize = Tokenize::Comment;
        return comment(stream, state);
    }
    if "^@!|<>#~.*-+\\/,=".contains(ch) {
        return Some("operator");
    }
    stream.eat_while(is_word);
    Some("variable")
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

fn string(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    let mut escaped = false;
    let mut end = false;
    while let Some(next) = stream.next() {
        if next == quote && !escaped {
            end = true;
            break;
        }
        escaped = !escaped && next == '\\';
    }
    if end || !escaped {
        state.tokenize = Tokenize::Base;
    }
    Some("string")
}

impl Mode for Oz {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        match state.tokenize {
            Tokenize::Base => base(stream, state),
            Tokenize::Comment => comment(stream, state),
            Tokenize::String(q) => string(stream, state, q),
            Tokenize::Class => {
                if stream.eat_space() {
                    return None;
                }
                stream.match_re(re!(stream r"([A-Z][A-Za-z0-9_]*)|(`.+`)"));
                state.tokenize = Tokenize::Base;
                Some("type")
            }
            Tokenize::Meth => {
                if stream.eat_space() {
                    return None;
                }
                stream.match_re(re!(stream r"([a-zA-Z][A-Za-z0-9_]*)|(`.+`)"));
                state.tokenize = Tokenize::Base;
                Some("def")
            }
            Tokenize::FunProc => {
                if stream.eat_space() {
                    return None;
                }
                if !state.has_passed_first_stage && stream.eat_char('{') {
                    state.has_passed_first_stage = true;
                    return Some("bracket");
                }
                if state.has_passed_first_stage {
                    stream.match_re(re!(stream r"([A-Z][A-Za-z0-9_]*)|(`.+`)|\$"));
                    state.has_passed_first_stage = false;
                    state.tokenize = Tokenize::Base;
                    return Some("def");
                }
                state.tokenize = Tokenize::Base;
                None
            }
        }
    }
}
