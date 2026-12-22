// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Pug, ported from CodeMirror's `pug.js`. The JavaScript inside Pug runs through
//! `js_lite` here, not CodeMirror's full JavaScript mode, and the original's check that an
//! attribute value is a complete JavaScript expression (it compiles the value) is a balance
//! check of brackets and quotes here.

use super::js_lite::{self, JsState};
use super::{re, Mode, Stream};

pub(crate) struct Pug;

#[derive(Default, Clone)]
pub(crate) struct State {
    java_script_line: bool,
    java_script_line_excludes_colon: bool,
    java_script_arguments: bool,
    java_script_arguments_depth: i32,
    is_interpolating: bool,
    interpolation_nesting: i32,
    js: JsState,
    rest_of_line: Option<&'static str>,
    is_include_filtered: bool,
    is_each: bool,
    last_tag: String,
    is_attrs: bool,
    attrs_nest: Vec<char>,
    in_attribute_name: bool,
    attr_value: String,
    mixin_call_after: bool,
    indent_token: Option<&'static str>,
}

/// What one reader gave: nothing (try the next reader), or a token with its style.
type Tok = Option<Option<&'static str>>;

/// Whether `value` (an attribute's `=` and what follows) is a complete expression: brackets
/// balanced, no string left open and no operator at the end.
fn complete_value(value: &str) -> bool {
    let v = value.trim_end().trim_end_matches(',').trim_end();
    let v = v.strip_prefix('!').unwrap_or(v);
    let Some(rest) = v.strip_prefix('=') else {
        return false;
    };
    let rest = rest.trim();
    if rest.is_empty() {
        return false;
    }
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in rest.chars() {
        if let Some(q) = quote {
            if c == q && !escaped {
                quote = None;
            }
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '"' | '\'' | '`' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    let last = rest.chars().last().unwrap_or(' ');
    quote.is_none() && depth == 0 && !"+-*/%=<>&|?:!,.(".contains(last)
}

fn js(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    js_lite::token(stream, &mut state.js)
}

fn rest_of_line(stream: &mut Stream, state: &mut State) -> Tok {
    if stream.sol() {
        state.rest_of_line = None;
    }
    let tok = state.rest_of_line.take()?;
    stream.skip_to_end();
    Some(Some(tok))
}

fn interpolation_continued(stream: &mut Stream, state: &mut State) -> Tok {
    if !state.is_interpolating {
        return None;
    }
    if stream.peek() == Some('}') {
        state.interpolation_nesting -= 1;
        if state.interpolation_nesting < 0 {
            stream.next();
            state.is_interpolating = false;
            return Some(Some("punctuation"));
        }
    } else if stream.peek() == Some('{') {
        state.interpolation_nesting += 1;
    }
    Some(js(stream, state))
}

fn include_filtered_continued(stream: &mut Stream, state: &mut State) -> Tok {
    if !state.is_include_filtered {
        return None;
    }
    let tok = filter(stream, state);
    state.is_include_filtered = false;
    state.rest_of_line = Some("string");
    tok.or(Some(None))
}

fn each_continued(stream: &mut Stream, state: &mut State) -> Tok {
    if !state.is_each {
        return None;
    }
    if stream.match_re(re!(stream r" in\b")).is_some() {
        state.java_script_line = true;
        state.is_each = false;
        return Some(Some("keyword"));
    }
    if stream.sol() || stream.eol() {
        state.is_each = false;
        return None;
    }
    if stream.next().is_some() {
        while !stream.looking_at(re!(stream r" in\b")) && stream.next().is_some() {}
        return Some(Some("variable"));
    }
    None
}

fn attrs_continued(stream: &mut Stream, state: &mut State) -> Tok {
    if !state.is_attrs {
        return None;
    }
    let close = match stream.peek() {
        Some('{') => Some('}'),
        Some('(') => Some(')'),
        Some('[') => Some(']'),
        _ => None,
    };
    if let Some(c) = close {
        state.attrs_nest.push(c);
    }
    if state.attrs_nest.last().copied() == stream.peek() && stream.peek().is_some() {
        state.attrs_nest.pop();
    } else if stream.eat_char(')') {
        state.is_attrs = false;
        return Some(Some("punctuation"));
    }
    if state.in_attribute_name && stream.match_re(re!(stream r"[^=,)!]+")).is_some() {
        if stream.peek() == Some('=') || stream.peek() == Some('!') {
            state.in_attribute_name = false;
            state.js = JsState::default();
        }
        return Some(Some("attribute"));
    }
    let tok = js(stream, state);
    if state.attrs_nest.is_empty()
        && matches!(tok, Some("string" | "variable" | "keyword"))
        && complete_value(&state.attr_value)
    {
        state.in_attribute_name = true;
        state.attr_value.clear();
        stream.pos = stream.start;
        return attrs_continued(stream, state);
    }
    state.attr_value.push_str(stream.current());
    Some(tok)
}

fn java_script(stream: &mut Stream, state: &mut State) -> Tok {
    if stream.sol() {
        state.java_script_line = false;
        state.java_script_line_excludes_colon = false;
    }
    if !state.java_script_line {
        return None;
    }
    if state.java_script_line_excludes_colon && stream.peek() == Some(':') {
        state.java_script_line = false;
        state.java_script_line_excludes_colon = false;
        return None;
    }
    let tok = js(stream, state);
    if stream.eol() {
        state.java_script_line = false;
    }
    Some(tok)
}

fn java_script_arguments(stream: &mut Stream, state: &mut State) -> Tok {
    if !state.java_script_arguments {
        return None;
    }
    if state.java_script_arguments_depth == 0 && stream.peek() != Some('(') {
        state.java_script_arguments = false;
        return None;
    }
    if stream.peek() == Some('(') {
        state.java_script_arguments_depth += 1;
    } else if stream.peek() == Some(')') {
        state.java_script_arguments_depth -= 1;
    }
    if state.java_script_arguments_depth == 0 {
        state.java_script_arguments = false;
        return None;
    }
    Some(js(stream, state))
}

fn call_arguments(stream: &mut Stream, state: &mut State) -> Tok {
    if !state.mixin_call_after {
        return None;
    }
    state.mixin_call_after = false;
    if !stream.looking_at(re!(stream r"\( *[-\w]+ *=")) {
        state.java_script_arguments = true;
        state.java_script_arguments_depth = 0;
    }
    Some(None)
}

fn filter(stream: &mut Stream, state: &mut State) -> Tok {
    if stream.match_re(re!(stream r":([\w\-]+)")).is_some() {
        state.indent_token = Some("string");
        return Some(Some("atom"));
    }
    None
}

/// The statements that start with a keyword.
fn keywords(stream: &mut Stream, state: &mut State) -> Tok {
    if stream.match_re(re!(stream r"yield\b")).is_some()
        || stream.match_re(re!(stream r"default\b")).is_some()
    {
        return Some(Some("keyword"));
    }
    if stream
        .match_re(re!(stream r"(?:doctype) *([^\n]+)?"))
        .is_some()
    {
        return Some(Some("meta"));
    }
    if stream.match_str("#{", true, false) {
        state.is_interpolating = true;
        state.interpolation_nesting = 0;
        return Some(Some("punctuation"));
    }
    if stream.match_re(re!(stream r"case\b")).is_some()
        || stream.match_re(re!(stream r"mixin\b")).is_some()
        || stream
            .match_re(re!(stream r"(if|unless|else if|else)\b"))
            .is_some()
        || stream.match_re(re!(stream r"while\b")).is_some()
    {
        state.java_script_line = true;
        return Some(Some("keyword"));
    }
    if stream.match_re(re!(stream r"when\b")).is_some() {
        state.java_script_line = true;
        state.java_script_line_excludes_colon = true;
        return Some(Some("keyword"));
    }
    if stream.match_re(re!(stream r"extends?\b")).is_some()
        || stream.match_re(re!(stream r"include\b")).is_some()
    {
        state.rest_of_line = Some("string");
        return Some(Some("keyword"));
    }
    if stream.match_re(re!(stream r"append\b")).is_some()
        || stream.match_re(re!(stream r"prepend\b")).is_some()
        || stream
            .match_re(re!(stream r"block\b *(?:(prepend|append)\b)?"))
            .is_some()
    {
        state.rest_of_line = Some("variable");
        return Some(Some("keyword"));
    }
    if stream.looking_at(re!(stream r"include:([a-zA-Z0-9\-]+)"))
        && stream.match_str("include", true, false)
    {
        state.is_include_filtered = true;
        return Some(Some("keyword"));
    }
    None
}

fn call(stream: &mut Stream, state: &mut State) -> Tok {
    if stream.match_re(re!(stream r"\+([-\w]+)")).is_some() {
        if !stream.looking_at(re!(stream r"\( *[-\w]+ *=")) {
            state.java_script_arguments = true;
            state.java_script_arguments_depth = 0;
        }
        return Some(Some("variable"));
    }
    if stream.match_str("+#{", false, false) {
        stream.next();
        state.mixin_call_after = true;
        stream.match_str("#{", true, false);
        state.is_interpolating = true;
        state.interpolation_nesting = 0;
        return Some(Some("punctuation"));
    }
    None
}

fn rest(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if stream.match_re(re!(stream r"(- *)?(each|for)\b")).is_some() {
        state.is_each = true;
        return Some("keyword");
    }
    if let Some(m) = stream.match_re(re!(stream r"(\w(?:[-:\w]*\w)?)/?")) {
        state.last_tag = m.get(1).map_or("", |g| g.as_str()).to_lowercase();
        return Some("tag");
    }
    if let Some(t) = filter(stream, state) {
        return t;
    }
    if stream.match_re(re!(stream r"(!?=|-)")).is_some() {
        state.java_script_line = true;
        return Some("punctuation");
    }
    if stream.match_re(re!(stream r"#([\w-]+)")).is_some() {
        return Some("builtin");
    }
    if stream.match_re(re!(stream r"\.([\w-]+)")).is_some() {
        return Some("className");
    }
    if stream.peek() == Some('(') {
        stream.next();
        state.is_attrs = true;
        state.attrs_nest.clear();
        state.in_attribute_name = true;
        state.attr_value.clear();
        return Some("punctuation");
    }
    if stream.match_re(re!(stream r"&attributes\b")).is_some() {
        state.java_script_arguments = true;
        state.java_script_arguments_depth = 0;
        return Some("keyword");
    }
    if stream.sol() && stream.eat_space() {
        return None;
    }
    if stream.match_re(re!(stream r"(?:\| ?| )([^\n]+)")).is_some() {
        return Some("string");
    }
    if stream.looking_at(re!(stream r"(<[^\n]*)")) {
        state.indent_token = Some("string");
        stream.skip_to_end();
        return state.indent_token;
    }
    if stream.match_re(re!(stream r" *//(-)?([^\n]*)")).is_some() {
        state.indent_token = Some("comment");
        return Some("comment");
    }
    if stream.match_re(re!(stream r": *")).is_some() {
        return None;
    }
    if stream.eat_char('.') {
        state.indent_token = Some("string");
        return None;
    }
    stream.next();
    None
}

impl Mode for Pug {
    type State = State;

    fn start(&self) -> State {
        State {
            in_attribute_name: true,
            ..State::default()
        }
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        let readers: [fn(&mut Stream, &mut State) -> Tok; 10] = [
            rest_of_line,
            interpolation_continued,
            include_filtered_continued,
            each_continued,
            attrs_continued,
            java_script,
            java_script_arguments,
            call_arguments,
            keywords,
            call,
        ];
        for reader in readers {
            let before = stream.pos;
            if let Some(tok) = reader(stream, state) {
                if stream.pos > before || tok.is_some() {
                    return tok;
                }
            }
        }
        rest(stream, state)
    }
}
