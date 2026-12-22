// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! ECL (HPCC), ported from CodeMirror's `ecl.js`. The context stack only feeds indentation,
//! so it is left out.

use super::{is_word, Mode, Stream};

pub(crate) struct Ecl;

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
    start_of_line: bool,
}

const KEYWORD: &str = " abs acos allnodes ascii asin asstring atan atan2 ave case choose choosen choosesets clustersize combine correlation cos cosh count covariance cron dataset dedup define denormalize distribute distributed distribution ebcdic enth error evaluate event eventextra eventname exists exp failcode failmessage fetch fromunicode getisvalid global graph group hash hash32 hash64 hashcrc hashmd5 having if index intformat isvalid iterate join keyunicode length library limit ln local log loop map matched matchlength matchposition matchtext matchunicode max merge mergejoin min nolocal nonempty normalize parse pipe power preload process project pull random range rank ranked realformat recordof regexfind regexreplace regroup rejected rollup round roundup row rowdiff sample set sin sinh sizeof soapcall sort sorted sqrt stepped stored sum table tan tanh thisnode topn tounicode transfer trim truncate typeof ungroup unicodeorder variance which workunit xmldecode xmlencode xmltext xmlunicode ";
const VARIABLE: &str = " apply assert build buildindex evaluate fail keydiff keypatch loadxml nothor notify output parallel sequential soapcall wait ";
const VARIABLE_2: &str = " __compressed__ all and any as atmost before beginc++ best between case const counter csv descend encrypt end endc++ endmacro except exclusive expire export extend false few first flat from full function group header heading hole ifblock import in interface joined keep keyed last left limit load local locale lookup macro many maxcount maxlength min skew module named nocase noroot noscan nosort not of only opt or outer overwrite packed partition penalty physicallength pipe quote record relationship repeat return right scan self separator service shared skew skip sql store terminator thor threshold token transform trim true type unicodeorder unsorted validate virtual whole wild within xml xpath ";
const VARIABLE_3: &str = " ascii big_endian boolean data decimal ebcdic integer pattern qstring real record rule set of string token udecimal unicode unsigned varstring varunicode ";
const BUILTIN: &str = " checkpoint deprecated failcode failmessage failure global independent onwarning persist priority recovery stored success wait when ";

fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

fn is_operator(c: char) -> bool {
    "+-*&%=<>!?|/".contains(c)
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
    if ch == '#' && state.start_of_line {
        stream.skip_to_end();
        return Some("meta");
    }
    if ch == '"' || ch == '\'' {
        state.tokenize = Tokenize::String(ch);
        return string(stream, state, ch);
    }
    if "[]{}(),;:.".contains(ch) {
        return None;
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
        stream.eat_while(is_operator);
        return Some("operator");
    }
    stream.eat_while(|c| is_word(c) || c == '$');
    let cur = stream.current().to_lowercase();
    if listed(KEYWORD, &cur) {
        return Some("keyword");
    }
    if listed(VARIABLE, &cur) {
        return Some("variable");
    }
    if listed(VARIABLE_2, &cur) {
        return Some("modifier");
    }
    if listed(VARIABLE_3, &cur) {
        return Some("type");
    }
    if listed(BUILTIN, &cur) {
        return Some("builtin");
    }
    // Data types written as a keyword and a size, such as string20 or unsigned_8.
    let stem = cur.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
    if stem.len() > 1 && stem.len() < cur.len() && listed(VARIABLE_3, stem) {
        return Some("type");
    }
    if matches!(cur.as_str(), "true" | "false" | "null") {
        return Some("atom");
    }
    None
}

impl Mode for Ecl {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.sol() {
            state.start_of_line = true;
        }
        if stream.eat_space() {
            return None;
        }
        let style = match state.tokenize {
            Tokenize::Base => base(stream, state),
            Tokenize::String(q) => string(stream, state, q),
            Tokenize::Comment => comment(stream, state),
        };
        if style != Some("comment") && style != Some("meta") {
            state.start_of_line = false;
        }
        style
    }
}
