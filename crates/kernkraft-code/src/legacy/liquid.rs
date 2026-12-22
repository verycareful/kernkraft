// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Liquid templates. Kern Desktop coloured Liquid with `@codemirror/lang-liquid`, a full
//! grammar rather than a legacy mode, so this tokeniser is my own in the same style: the
//! markup around Liquid as tags, attributes and comments, and inside `{{ }}` and `{% %}` the
//! tags, filters, strings, numbers, operators and names. `{% comment %}` blocks show as
//! comments and `{% raw %}` blocks stay plain.

use super::{is_space, is_word, re, Mode, Stream};

pub(crate) struct Liquid;

#[derive(Default, Clone, Copy, PartialEq)]
enum Where {
    #[default]
    Markup,
    /// Inside a tag's attributes, after `<name`.
    Tag,
    HtmlComment,
    /// Inside `{{ }}` (true) or `{% %}` (false).
    Liquid(bool),
    /// Inside a `{% comment %}` block.
    Comment,
    /// Inside a `{% raw %}` block.
    Raw,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    at: Where,
    /// The markup to go back to when a Liquid part closes inside a tag.
    in_tag: bool,
    /// The last Liquid token was a pipe, so the next name is a filter.
    after_pipe: bool,
    /// The next name is the tag's name (just after `{%`).
    tag_name: bool,
}

const TAGS: &str = " if elsif else endif unless endunless case when endcase for endfor in break continue cycle tablerow endtablerow assign capture endcapture increment decrement include render with as layout section sections schema endschema style endstyle javascript endjavascript form endform paginate endpaginate liquid echo comment endcomment raw endraw ";
const WORDS: &str = " and or contains not with as in by limit offset reversed ";
const ATOMS: &str = " true false nil null empty blank ";

fn markup(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if stream.match_str("{{", true, false) {
        state.at = Where::Liquid(true);
        return Some("punctuation");
    }
    if stream.match_str("{%", true, false) {
        stream.eat_char('-');
        state.at = Where::Liquid(false);
        state.tag_name = true;
        return Some("punctuation");
    }
    if stream.match_str("<!--", true, false) {
        state.at = Where::HtmlComment;
        return html_comment(stream, state);
    }
    if stream.match_re(re!(stream r"</?[A-Za-z][\w:-]*")).is_some() {
        state.at = Where::Tag;
        state.in_tag = true;
        return Some("tag");
    }
    stream.next();
    while let Some(c) = stream.peek() {
        if c == '{' || c == '<' {
            break;
        }
        stream.next();
    }
    None
}

fn tag(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if stream.eat_space() {
        return None;
    }
    if stream.match_str("{{", true, false) {
        state.at = Where::Liquid(true);
        return Some("punctuation");
    }
    if stream.match_str("{%", true, false) {
        state.at = Where::Liquid(false);
        state.tag_name = true;
        return Some("punctuation");
    }
    if stream.match_str("/>", true, false) || stream.match_str(">", true, false) {
        state.at = Where::Markup;
        state.in_tag = false;
        return Some("tag");
    }
    let ch = stream.next()?;
    if ch == '"' || ch == '\'' {
        while let Some(c) = stream.next() {
            if c == ch {
                break;
            }
        }
        return Some("string");
    }
    if ch == '=' {
        return None;
    }
    stream.eat_while(|c| !is_space(c) && !"=>/\"'{".contains(c));
    Some("attribute")
}

fn html_comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    match stream.rest().find("-->") {
        Some(at) => {
            stream.pos += at + 3;
            state.at = Where::Markup;
        }
        None => stream.skip_to_end(),
    }
    Some("comment")
}

/// Skips a block to its `{% end… %}` tag, which closes it.
fn block(
    stream: &mut Stream,
    state: &mut State,
    end: &str,
    style: Option<&'static str>,
) -> Option<&'static str> {
    let close = re!(plain r"\{%-?\s*end(comment|raw)\s*-?%\}");
    let found = close.and_then(|r| r.find(stream.rest()).ok().flatten());
    match found {
        Some(m) if m.as_str().contains(end) => {
            stream.pos += m.end();
            state.at = Where::Markup;
        }
        _ => stream.skip_to_end(),
    }
    style
}

fn liquid(stream: &mut Stream, state: &mut State, output: bool) -> Option<&'static str> {
    if stream.eat_space() {
        return None;
    }
    let close = if output { "}}" } else { "%}" };
    stream.eat_char('-');
    if stream.match_str(close, true, false) {
        state.at = if state.in_tag {
            Where::Tag
        } else {
            Where::Markup
        };
        state.after_pipe = false;
        state.tag_name = false;
        return Some("punctuation");
    }
    if stream.pos > stream.start {
        stream.pos = stream.start;
    }
    let ch = stream.next()?;
    if ch == '"' || ch == '\'' {
        while let Some(c) = stream.next() {
            if c == ch {
                break;
            }
        }
        state.after_pipe = false;
        return Some("string");
    }
    if ch.is_ascii_digit() || (ch == '-' && stream.peek().is_some_and(|c| c.is_ascii_digit())) {
        stream.eat_while(|c| c.is_ascii_digit() || c == '.');
        return Some("number");
    }
    if ch == '|' {
        state.after_pipe = true;
        return Some("operator");
    }
    if "=!<>".contains(ch) || (ch == '.' && stream.eat_char('.')) {
        stream.eat_while(|c| "=!<>".contains(c));
        return Some("operator");
    }
    if is_word(ch) {
        let after_dot = stream.string[..stream.start].ends_with('.');
        stream.eat_while(|c| is_word(c) || c == '-' || c == '?');
        let word = stream.current();
        if state.tag_name {
            state.tag_name = false;
            if word == "comment" {
                stream.match_re(re!(stream r"\s*-?%\}"));
                state.at = Where::Comment;
                return Some("keyword");
            }
            if word == "raw" {
                stream.match_re(re!(stream r"\s*-?%\}"));
                state.at = Where::Raw;
                return Some("keyword");
            }
            if TAGS.contains(&format!(" {word} ")) {
                return Some("keyword");
            }
        }
        if state.after_pipe {
            state.after_pipe = false;
            return Some("builtin");
        }
        if after_dot {
            return Some("property");
        }
        if WORDS.contains(&format!(" {word} ")) || TAGS.contains(&format!(" {word} ")) {
            return Some("keyword");
        }
        if ATOMS.contains(&format!(" {word} ")) {
            return Some("atom");
        }
        return Some("variable");
    }
    None
}

impl Mode for Liquid {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        match state.at {
            Where::Markup => markup(stream, state),
            Where::Tag => tag(stream, state),
            Where::HtmlComment => html_comment(stream, state),
            Where::Liquid(output) => liquid(stream, state, output),
            Where::Comment => block(stream, state, "comment", Some("comment")),
            Where::Raw => block(stream, state, "raw", None),
        }
    }
}
