// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Web IDL, ported from CodeMirror's `webidl.js`.

use super::{re, test, Mode, Stream};

pub(crate) struct WebIdl;

#[derive(Default, Clone)]
pub(crate) struct State {
    in_comment: bool,
    last_token: String,
    start_def: bool,
    end_def: bool,
}

const BUILTINS: &str = r"((Clamp)|(Constructor)|(EnforceRange)|(Exposed)|(ImplicitThis)|(Global)|(PrimaryGlobal)|(LegacyArrayClass)|(LegacyUnenumerableNamedProperties)|(LenientThis)|(NamedConstructor)|(NewObject)|(NoInterfaceObject)|(OverrideBuiltins)|(PutForwards)|(Replaceable)|(SameObject)|(TreatNonObjectAsNull)|(TreatNullAs)|(EmptyString)|(Unforgeable)|(Unscopeable))\b";
const TYPES: &str = r"((unsigned)|(short)|(long)|(unrestricted)|(float)|(double)|(boolean)|(byte)|(octet)|(Promise)|(ArrayBuffer)|(DataView)|(Int8Array)|(Int16Array)|(Int32Array)|(Uint8Array)|(Uint16Array)|(Uint32Array)|(Uint8ClampedArray)|(Float32Array)|(Float64Array)|(ByteString)|(DOMString)|(USVString)|(sequence)|(object)|(RegExp)|(Error)|(DOMException)|(FrozenArray)|(any)|(void))\b";
const KEYWORDS: &str = r"((attribute)|(callback)|(const)|(deleter)|(dictionary)|(enum)|(getter)|(implements)|(inherit)|(interface)|(iterable)|(legacycaller)|(maplike)|(partial)|(required)|(serializer)|(setlike)|(setter)|(static)|(stringifier)|(typedef)|(optional)|(readonly)|(or))\b";
const ATOMS: &str = r"((true)|(false)|(Infinity)|(NaN)|(null))\b";
const IDENTIFIER: &str = r"_?[A-Za-z][0-9A-Z_a-z-]*";

fn read(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if stream.eat_space() {
        return None;
    }
    if state.in_comment {
        if stream.match_re(re!(stream r".*?\*/")).is_some() {
            state.in_comment = false;
            return Some("comment");
        }
        stream.skip_to_end();
        return Some("comment");
    }
    if stream.match_str("//", true, false) {
        stream.skip_to_end();
        return Some("comment");
    }
    if stream.match_re(re!(stream r"/\*.*?\*/")).is_some() {
        return Some("comment");
    }
    if stream.match_re(re!(stream r"/\*.*")).is_some() {
        state.in_comment = true;
        return Some("comment");
    }
    if stream.looking_at(re!(stream r"-?[0-9.]"))
        && (stream.match_re(re!(stream r"-?([1-9][0-9]*|0[Xx][0-9A-Fa-f]+|0[0-7]*)")).is_some()
            || stream
                .match_re(re!(stream r"-?(([0-9]+\.[0-9]*|[0-9]*\.[0-9]+)([Ee][+-]?[0-9]+)?|[0-9]+[Ee][+-]?[0-9]+)"))
                .is_some())
    {
        return Some("number");
    }
    if stream.match_re(re!(stream r#""[^"]*""#)).is_some() {
        return Some("string");
    }
    if state.start_def && stream.match_re(re!(stream IDENTIFIER)).is_some() {
        return Some("def");
    }
    if state.end_def
        && stream
            .match_re(re!(stream format!(r"{IDENTIFIER}(?=\s*;)")))
            .is_some()
    {
        state.end_def = false;
        return Some("def");
    }
    if stream.match_re(re!(stream KEYWORDS)).is_some() {
        return Some("keyword");
    }
    if stream.match_re(re!(stream TYPES)).is_some() {
        let next = stream
            .match_re_peek(re!(stream r"\s*(.+?)\b"))
            .unwrap_or_default();
        let last = state.last_token.as_str();
        if last == ":" || last == "implements" || next == "implements" || next == "=" {
            return Some("builtin");
        }
        return Some("type");
    }
    if stream.match_re(re!(stream BUILTINS)).is_some() {
        return Some("builtin");
    }
    if stream.match_re(re!(stream ATOMS)).is_some() {
        return Some("atom");
    }
    if stream.match_re(re!(stream IDENTIFIER)).is_some() {
        return Some("variable");
    }
    if stream.match_re(re!(stream r"[:<=>?]")).is_some() {
        return Some("operator");
    }
    stream.next();
    None
}

impl Mode for WebIdl {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        let style = read(stream, state);
        if let Some(s) = style {
            let cur = stream.current();
            state.last_token = cur.to_string();
            if s == "keyword" {
                state.start_def = test(
                    re!(plain r"^((callback)|(dictionary)|(enum)|(interface))\b"),
                    cur,
                );
                state.end_def = state.end_def || test(re!(plain r"^((typedef))\b"), cur);
            } else {
                state.start_def = false;
            }
        }
        style
    }
}
