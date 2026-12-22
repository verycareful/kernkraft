// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Scala, ported from CodeMirror's `clike.js` with its Scala settings. bat's Scala syntax
//! loops for ever on lines such as `a: b @+`, so Scala is coloured here instead. The context
//! stack only feeds indentation and the `=>` hook, so both are left out; a name after a
//! definition keyword (`def`, `val`, `class` and the rest) still shows as a definition.

use super::{is_word, re, Mode, Stream};

pub(crate) struct Scala;

#[derive(Default, Clone, Copy)]
enum Tokenize {
    #[default]
    Base,
    String(char),
    TripleString,
    /// A block comment, and how many are open: Scala's nest.
    Comment(u32),
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    prev_was_def_keyword: bool,
}

const KEYWORDS: &str = " abstract case catch class def do else extends final finally for forSome if implicit import lazy match new null object override package private protected return sealed super this throw trait try type val var while with yield _ assert assume require print println printf readLine readBoolean readByte readShort readChar readInt readLong readFloat readDouble ";
const TYPES: &str = " AnyVal App Application Array BufferedIterator BigDecimal BigInt Char Console Either Enumeration Equiv Error Exception Fractional Function IndexedSeq Int Integral Iterable Iterator List Map Numeric Nil NotNull Option Ordered Ordering PartialFunction PartialOrdering Product Proxy Range Responder Seq Serializable Set Specializable Stream StringBuilder StringContext Symbol Throwable Traversable TraversableOnce Tuple Unit Vector Boolean Byte Character CharSequence Class ClassLoader Cloneable Comparable Compiler Double Float Integer Long Math Number Object Package Pair Process Runtime Runnable SecurityManager Short StackTraceElement StrictMath String StringBuffer System Thread ThreadGroup ThreadLocal Triple Void ";
const DEF_KEYWORDS: &str = " class enum def object package trait type val var ";

fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

fn is_operator(c: char) -> bool {
    "+-*&%=<>!?|/#:@".contains(c)
}

fn is_identifier(c: char) -> bool {
    is_word(c) || c == '$' || c >= '\u{a1}'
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
    // Scala's strings may run on to the next line, as in the original's settings.
    if end {
        state.tokenize = Tokenize::Base;
    }
    Some("string")
}

fn triple_string(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut escaped = false;
    while !stream.eol() {
        if !escaped && stream.match_str("\"\"\"", true, false) {
            state.tokenize = Tokenize::Base;
            break;
        }
        escaped = stream.next() == Some('\\') && !escaped;
    }
    Some("string")
}

fn comment(stream: &mut Stream, state: &mut State, mut depth: u32) -> Option<&'static str> {
    while let Some(ch) = stream.next() {
        if ch == '*' && stream.eat_char('/') {
            depth -= 1;
            if depth == 0 {
                state.tokenize = Tokenize::Base;
                return Some("comment");
            }
        } else if ch == '/' && stream.eat_char('*') {
            depth += 1;
        }
    }
    state.tokenize = Tokenize::Comment(depth);
    Some("comment")
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    match ch {
        '@' => {
            stream.eat_while(|c| is_word(c) || c == '$');
            return Some("meta");
        }
        '"' if stream.match_str("\"\"", true, false) => {
            state.tokenize = Tokenize::TripleString;
            return triple_string(stream, state);
        }
        '\'' => {
            if stream
                .match_re(re!(stream r"(?:\\[^'\s]+|[^\\'])'"))
                .is_some()
            {
                return Some("character");
            }
            stream.eat_while(is_identifier);
            return Some("atom");
        }
        '/' if stream.eat_char('*') => {
            return comment(stream, state, 1);
        }
        _ => {}
    }
    if ch == '"' {
        state.tokenize = Tokenize::String(ch);
        return string(stream, state, ch);
    }
    if ch.is_ascii_digit() || ch == '.' {
        stream.backup(1);
        if stream
            .match_re(re!(stream r"(?i)(?:0x[a-f\d]+|0b[01]+|(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)(u|ll?|l|f)?"))
            .is_some()
        {
            return Some("number");
        }
        stream.next();
    }
    if "[]{}(),;:.".contains(ch) {
        return None;
    }
    if ch == '/' && stream.eat_char('/') {
        stream.skip_to_end();
        return Some("comment");
    }
    if is_operator(ch) {
        while !stream.looking_at(re!(stream r"/[/*]")) && stream.eat(is_operator).is_some() {}
        return Some("operator");
    }
    stream.eat_while(is_identifier);
    let cur = stream.current();
    if listed(KEYWORDS, cur) {
        return Some("keyword");
    }
    if listed(TYPES, cur) {
        return Some("type");
    }
    if matches!(cur, "true" | "false" | "null") {
        return Some("atom");
    }
    Some("variable")
}

impl Mode for Scala {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        let mut style = match state.tokenize {
            Tokenize::Base => base(stream, state),
            Tokenize::String(q) => string(stream, state, q),
            Tokenize::TripleString => triple_string(stream, state),
            Tokenize::Comment(depth) => comment(stream, state, depth),
        };
        if style == Some("comment") || style == Some("meta") {
            return style;
        }
        if style == Some("variable") && state.prev_was_def_keyword {
            style = Some("def");
        }
        state.prev_was_def_keyword =
            style == Some("keyword") && listed(DEF_KEYWORDS, stream.current());
        style
    }
}
