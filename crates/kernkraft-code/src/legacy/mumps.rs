// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! MUMPS (M), ported from CodeMirror's `mumps.js`. The original colours only the opening
//! quote of a string; here the whole string is coloured.

use super::{is_word, re, Mode, Stream};

pub(crate) struct Mumps;

#[derive(Default, Clone)]
pub(crate) struct State {
    label: bool,
    command_mode: i8,
}

const COMMANDS: &str = r"(?i)((break)|(close)|(do)|(else)|(for)|(goto)|(halt)|(hang)|(if)|(job)|(kill)|(lock)|(merge)|(new)|(open)|(quit)|(read)|(set)|(tcommit)|(trollback)|(tstart)|(use)|(view)|(write)|(xecute)|(b)|(c)|(d)|(e)|(f)|(g)|(h)|(i)|(j)|(k)|(l)|(m)|(n)|(o)|(q)|(r)|(s)|(tc)|(tro)|(ts)|(u)|(v)|(w)|(x))\b";
const FUNCS: &str = r"(?i)((\$ascii)|(\$char)|(\$data)|(\$ecode)|(\$estack)|(\$etrap)|(\$extract)|(\$find)|(\$fnumber)|(\$get)|(\$horolog)|(\$io)|(\$increment)|(\$job)|(\$justify)|(\$length)|(\$name)|(\$next)|(\$order)|(\$piece)|(\$qlength)|(\$qsubscript)|(\$query)|(\$quit)|(\$random)|(\$reverse)|(\$select)|(\$stack)|(\$test)|(\$text)|(\$translate)|(\$view)|(\$x)|(\$y)|(\$a)|(\$c)|(\$d)|(\$e)|(\$ec)|(\$es)|(\$et)|(\$f)|(\$fn)|(\$g)|(\$h)|(\$i)|(\$j)|(\$l)|(\$n)|(\$na)|(\$o)|(\$p)|(\$q)|(\$ql)|(\$qs)|(\$r)|(\$re)|(\$s)|(\$st)|(\$t)|(\$tr)|(\$v)|(\$z))\b";

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if stream.sol() {
        state.label = true;
        state.command_mode = 0;
    }
    let ch = stream.peek();
    if ch == Some(' ') || ch == Some('\t') {
        state.label = false;
        if state.command_mode == 0 {
            state.command_mode = 1;
        } else if state.command_mode < 0 || state.command_mode == 2 {
            state.command_mode = 0;
        }
    } else if ch != Some('.') && state.command_mode > 0 {
        state.command_mode = if ch == Some(':') { -1 } else { 2 };
    }
    if ch == Some('(') || ch == Some('\t') {
        state.label = false;
    }
    if ch == Some(';') {
        stream.skip_to_end();
        return Some("comment");
    }
    if stream
        .match_re(re!(stream r"[-+]?\d+(\.\d+)?([eE][-+]?\d+)?"))
        .is_some()
    {
        return Some("number");
    }
    if ch == Some('"') {
        stream.next();
        if stream.skip_to('"') {
            stream.next();
            return Some("string");
        }
        stream.skip_to_end();
        return Some("error");
    }
    if stream
        .match_re(re!(stream r"('=)|(<=)|(>=)|('>)|('<)|(\[\[)|(\]\])"))
        .is_some()
        || stream
            .match_re(re!(stream r"[+\-*/&#!_?\\<>='\[\]]"))
            .is_some()
    {
        return Some("operator");
    }
    if stream.match_re(re!(stream r"[.,:]")).is_some() {
        return None;
    }
    if ch == Some('(') || ch == Some(')') {
        stream.next();
        return Some("bracket");
    }
    if state.command_mode > 0 && stream.match_re(re!(stream COMMANDS)).is_some() {
        return Some("controlKeyword");
    }
    if stream.match_re(re!(stream FUNCS)).is_some() {
        return Some("builtin");
    }
    if stream
        .match_re(re!(stream r"[%A-Za-z][A-Za-z0-9]*"))
        .is_some()
    {
        return Some("variable");
    }
    if ch == Some('$') || ch == Some('^') {
        stream.next();
        return Some("builtin");
    }
    if ch == Some('@') {
        stream.next();
        return Some("string.special");
    }
    if ch.is_some_and(|c| is_word(c) || c == '%') {
        stream.eat_while(|c| is_word(c) || c == '%');
        return Some("variable");
    }
    stream.next();
    Some("error")
}

impl Mode for Mumps {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        let style = base(stream, state);
        if state.label {
            return Some("tag");
        }
        style
    }
}
