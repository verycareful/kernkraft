// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Eiffel, ported from CodeMirror's `eiffel.js`.

use super::{re, test, Mode, Stream};

pub(crate) struct Eiffel;

#[derive(Default, Clone)]
pub(crate) struct State {
    /// The quote of a string that goes on to the next line.
    quote: Option<char>,
}

const KEYWORDS: &[&str] = &[
    "note",
    "across",
    "when",
    "variant",
    "until",
    "unique",
    "undefine",
    "then",
    "strip",
    "select",
    "retry",
    "rescue",
    "require",
    "rename",
    "reference",
    "redefine",
    "prefix",
    "once",
    "old",
    "obsolete",
    "loop",
    "local",
    "like",
    "is",
    "inspect",
    "infix",
    "include",
    "if",
    "frozen",
    "from",
    "external",
    "export",
    "ensure",
    "end",
    "elseif",
    "else",
    "do",
    "creation",
    "create",
    "check",
    "alias",
    "agent",
    "separate",
    "invariant",
    "inherit",
    "indexing",
    "feature",
    "expanded",
    "deferred",
    "class",
    "Void",
    "True",
    "Result",
    "Precursor",
    "False",
    "Current",
    "attached",
    "detachable",
    "as",
    "and",
    "implies",
    "not",
    "or",
];

fn quoted(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    let mut escaped = false;
    while let Some(ch) = stream.next() {
        if ch == quote && !escaped {
            state.quote = None;
            break;
        }
        escaped = !escaped && ch == '%';
    }
    Some("string")
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if stream.eat_space() {
        return None;
    }
    let ch = stream.next()?;
    if ch == '"' || ch == '\'' {
        state.quote = Some(ch);
        return quoted(stream, state, ch);
    }
    if ch == '-' && stream.eat_char('-') {
        stream.skip_to_end();
        return Some("comment");
    }
    if ch == ':' && stream.eat_char('=') {
        return Some("operator");
    }
    if ch.is_ascii_digit() {
        stream.eat_while(|c| "xXbBCc.".contains(c) || c.is_ascii_digit());
        stream.eat(|c| c == '?' || c == '!');
        return Some("variable");
    }
    if ch.is_ascii_alphanumeric() || ch == '_' {
        stream.eat_while(|c| c.is_ascii_alphanumeric() || c == '_');
        stream.eat(|c| c == '?' || c == '!');
        return Some("variable");
    }
    if "=+-/*^%<>~".contains(ch) {
        stream.eat_while(|c| "=+-/*^%<>~".contains(c));
        return Some("operator");
    }
    None
}

impl Mode for Eiffel {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        let style = match state.quote {
            Some(q) => quoted(stream, state, q),
            None => base(stream, state),
        };
        if style != Some("variable") {
            return style;
        }
        let word = stream.current();
        Some(if KEYWORDS.contains(&word) {
            "keyword"
        } else if matches!(word, ":=" | "and then" | "and" | "or" | "<<" | ">>") {
            "operator"
        } else if test(re!(plain r"^[A-Z][A-Z_0-9]*$"), word) {
            "tag"
        } else if test(re!(plain r"^0[bB][0-1]+$"), word)
            || test(re!(plain r"^0[cC][0-7]+$"), word)
            || test(re!(plain r"^0[xX][a-fA-F0-9]+$"), word)
            || test(re!(plain r"^([0-9]+\.[0-9]*)|([0-9]*\.[0-9]+)$"), word)
            || test(re!(plain r"^[0-9]+$"), word)
        {
            "number"
        } else {
            "variable"
        })
    }
}
