// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Pig Latin, ported from CodeMirror's `pig.js`. The original shows strings as errors; here
//! they show as strings.

use super::{is_word, Mode, Stream};

pub(crate) struct Pig;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    Comment,
    String(char),
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
}

const BUILTINS: &str = " ABS ACOS ARITY ASIN ATAN AVG BAGSIZE BINSTORAGE BLOOM BUILDBLOOM CBRT CEIL CONCAT COR COS COSH COUNT COUNT_STAR COV CONSTANTSIZE CUBEDIMENSIONS DIFF DISTINCT DOUBLEABS DOUBLEAVG DOUBLEBASE DOUBLEMAX DOUBLEMIN DOUBLEROUND DOUBLESUM EXP FLOOR FLOATABS FLOATAVG FLOATMAX FLOATMIN FLOATROUND FLOATSUM GENERICINVOKER INDEXOF INTABS INTAVG INTMAX INTMIN INTSUM INVOKEFORDOUBLE INVOKEFORFLOAT INVOKEFORINT INVOKEFORLONG INVOKEFORSTRING INVOKER ISEMPTY JSONLOADER JSONMETADATA JSONSTORAGE LAST_INDEX_OF LCFIRST LOG LOG10 LOWER LONGABS LONGAVG LONGMAX LONGMIN LONGSUM MAX MIN MAPSIZE MONITOREDUDF NONDETERMINISTIC OUTPUTSCHEMA PIGSTORAGE PIGSTREAMING RANDOM REGEX_EXTRACT REGEX_EXTRACT_ALL REPLACE ROUND SIN SINH SIZE SQRT STRSPLIT SUBSTRING SUM STRINGCONCAT STRINGMAX STRINGMIN STRINGSIZE TAN TANH TOBAG TOKENIZE TOMAP TOP TOTUPLE TRIM TEXTLOADER TUPLESIZE UCFIRST UPPER UTF8STORAGECONVERTER ";
const KEYWORDS: &str = " VOID IMPORT RETURNS DEFINE LOAD FILTER FOREACH ORDER CUBE DISTINCT COGROUP JOIN CROSS UNION SPLIT INTO IF OTHERWISE ALL AS BY USING INNER OUTER ONSCHEMA PARALLEL PARTITION GROUP AND OR NOT GENERATE FLATTEN ASC DESC IS STREAM THROUGH STORE MAPREDUCE SHIP CACHE INPUT OUTPUT STDERROR STDIN STDOUT LIMIT SAMPLE LEFT RIGHT FULL EQ GT LT GTE LTE NEQ MATCHES TRUE FALSE DUMP ";
const TYPES: &str = " BOOLEAN INT LONG FLOAT DOUBLE CHARARRAY BYTEARRAY BAG TUPLE MAP ";

/// Whether `word` is in a space-separated list that starts and ends with a space.
fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {} ", word.to_uppercase()))
}

fn is_operator(c: char) -> bool {
    "*+-%<>=&?:/!|".contains(c)
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut is_end = false;
    while let Some(ch) = stream.next() {
        if ch == '/' && is_end {
            state.tokenize = Tokenize::Base;
            break;
        }
        is_end = ch == '*';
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

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch == '"' || ch == '\'' {
        state.tokenize = Tokenize::String(ch);
        return string(stream, state, ch);
    }
    if "[]{}(),;.".contains(ch) {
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
        stream.eat_while(is_operator);
        return Some("operator");
    }
    if ch == '-' {
        if stream.eat_char('-') {
            stream.skip_to_end();
            return Some("comment");
        }
        stream.eat_while(is_operator);
        return Some("operator");
    }
    if is_operator(ch) {
        stream.eat_while(is_operator);
        return Some("operator");
    }
    stream.eat_while(|c| is_word(c) || c == '$');
    let word = stream.current();
    if listed(KEYWORDS, word) && !stream.eat_char(')') && !stream.eat_char('.') {
        return Some("keyword");
    }
    let word = stream.current();
    if listed(BUILTINS, word) {
        return Some("builtin");
    }
    if listed(TYPES, word) {
        return Some("type");
    }
    Some("variable")
}

impl Mode for Pig {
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
            Tokenize::Comment => comment(stream, state),
            Tokenize::String(q) => string(stream, state, q),
        }
    }
}
