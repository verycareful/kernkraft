// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! XQuery, ported from CodeMirror's `xquery.js`. Two loops of the original that never end on
//! an unclosed quote stop at the line's end here, and an XML comment, CDATA section or
//! processing instruction that runs over lines is coloured on every line.

use super::{is_space, is_word, re, Mode, Stream};

pub(crate) struct XQuery;

const BASIC: &str = " after all allowing ancestor ancestor-or-self any array as ascending at attribute base-uri before boundary-space by case cast castable catch child collation comment construction contains content context copy copy-namespaces count decimal-format declare default delete descendant descendant-or-self descending diacritics different distance document document-node element else empty empty-sequence encoding end entire every exactly except external first following following-sibling for from ftand ftnot ft-option ftor function fuzzy greatest group if import in inherit insensitive insert instance intersect into invoke is item language last lax least let levels lowercase map modify module most namespace next no node nodes no-inherit no-preserve not occurs of only option order ordered ordering paragraph paragraphs parent phrase preceding preceding-sibling preserve previous processing-instruction relationship rename replace return revalidation same satisfies schema schema-attribute schema-element score self sensitive sentence sentences sequence skip sliding some stable start stemming stop strict strip switch text then thesaurus times to transform treat try tumbling type typeswitch union unordered update updating uppercase using validate value variable version weight when where wildcards window with without word words xquery ";
const TYPES: &str = " xs:anyAtomicType xs:anySimpleType xs:anyType xs:anyURI xs:base64Binary xs:boolean xs:byte xs:date xs:dateTime xs:dateTimeStamp xs:dayTimeDuration xs:decimal xs:double xs:duration xs:ENTITIES xs:ENTITY xs:float xs:gDay xs:gMonth xs:gMonthDay xs:gYear xs:gYearMonth xs:hexBinary xs:ID xs:IDREF xs:IDREFS xs:int xs:integer xs:item xs:java xs:language xs:long xs:Name xs:NCName xs:negativeInteger xs:NMTOKEN xs:NMTOKENS xs:nonNegativeInteger xs:nonPositiveInteger xs:normalizedString xs:NOTATION xs:numeric xs:positiveInteger xs:precisionDecimal xs:QName xs:short xs:string xs:time xs:token xs:unsignedByte xs:unsignedInt xs:unsignedLong xs:unsignedShort xs:untyped xs:untypedAtomic xs:yearMonthDuration ";
const OPERATORS: &str = " eq ne lt le gt ge := = > >= < <= . | ? and or div idiv mod * / + - ";
const AXES: &str = " self:: attribute:: child:: descendant:: descendant-or-self:: parent:: ancestor:: ancestor-or-self:: following:: preceding:: following-sibling:: preceding-sibling:: ";

#[derive(Clone, Copy, PartialEq)]
enum Tokenize {
    Base,
    Comment,
    /// A string, and where to go back to once it closes, if not to the state below it.
    String(char, bool),
    Variable,
    Tag(bool),
    Attribute,
    XmlComment,
    Cdata,
    PreProcessing,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    CodeBlock,
    Comment,
    String,
    Paren,
    Bracket,
    Tag,
    Attribute,
    XmlConstructor,
}

#[derive(Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    stack: Vec<(Kind, Option<Tokenize>)>,
}

fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

/// A known word's kind and style: (axis specifier?, style).
fn known(word: &str) -> Option<(bool, Option<&'static str>)> {
    if word == "," {
        Some((false, None))
    } else if listed(BASIC, word) || listed(OPERATORS, word) {
        Some((false, Some("keyword")))
    } else if listed(TYPES, word) {
        Some((false, Some("atom")))
    } else if listed(AXES, word) {
        Some((true, Some("qualifier")))
    } else {
        None
    }
}

fn is_in(state: &State, kind: Kind) -> bool {
    state.stack.last().is_some_and(|(k, _)| *k == kind)
}

fn push(state: &mut State, kind: Kind, tokenize: Option<Tokenize>) {
    state.stack.push((kind, tokenize));
}

fn pop(state: &mut State) {
    state.stack.pop();
    state.tokenize = state
        .stack
        .last()
        .and_then(|(_, t)| *t)
        .unwrap_or(Tokenize::Base);
}

fn is_variable_char(c: char) -> bool {
    is_word(c) || c == '$' || c == '-'
}

fn run(stream: &mut Stream, state: &mut State, which: Tokenize) -> Option<&'static str> {
    match which {
        Tokenize::Base => base(stream, state),
        Tokenize::Comment => comment(stream, state),
        Tokenize::String(q, back) => string(stream, state, q, back),
        Tokenize::Variable => variable(stream, state),
        Tokenize::Tag(close) => tag(stream, state, close),
        Tokenize::Attribute => attribute(stream, state),
        Tokenize::XmlComment => until(stream, state, '-', "->", "comment"),
        Tokenize::Cdata => until(stream, state, ']', "]", "comment"),
        Tokenize::PreProcessing => until(stream, state, '?', ">", "processingInstruction"),
    }
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    let is_eq_name = match ch {
        '"' => stream.looking_at(re!(stream r#"[^"]+":"#)),
        '\'' => stream.looking_at(re!(stream r#"[^"]+':"#)),
        _ => false,
    };
    if ch == '<' {
        if stream.match_str("!--", true, false) {
            state.tokenize = Tokenize::XmlComment;
            return run(stream, state, Tokenize::XmlComment);
        }
        if stream.match_str("![CDATA", false, false) {
            state.tokenize = Tokenize::Cdata;
            return Some("tag");
        }
        if stream.match_str("?", false, false) {
            state.tokenize = Tokenize::PreProcessing;
            return run(stream, state, Tokenize::PreProcessing);
        }
        let close = stream.eat_char('/');
        stream.eat_space();
        stream.eat_while(|c| !is_space(c) && c != '\u{a0}' && !"=<>\"'/?".contains(c));
        state.tokenize = Tokenize::Tag(close);
        return tag(stream, state, close);
    }
    if ch == '{' {
        push(state, Kind::CodeBlock, None);
        return None;
    }
    if ch == '}' {
        pop(state);
        return None;
    }
    if is_in(state, Kind::Tag) {
        if ch == '>' {
            return Some("tag");
        }
        if ch == '/' && stream.eat_char('>') {
            pop(state);
            return Some("tag");
        }
        return Some("variable");
    }
    if ch.is_ascii_digit() {
        stream.match_re(re!(stream r"\d*(?:\.\d*)?(?:E[+\-]?\d+)?"));
        return Some("atom");
    }
    if ch == '(' && stream.eat_char(':') {
        push(state, Kind::Comment, None);
        state.tokenize = Tokenize::Comment;
        return comment(stream, state);
    }
    if !is_eq_name && (ch == '"' || ch == '\'') {
        return start_string(stream, state, ch, false);
    }
    if ch == '$' {
        state.tokenize = Tokenize::Variable;
        return variable(stream, state);
    }
    if ch == ':' && stream.eat_char('=') {
        return Some("keyword");
    }
    match ch {
        '(' => {
            push(state, Kind::Paren, None);
            return None;
        }
        ')' | ']' => {
            pop(state);
            return None;
        }
        '[' => {
            push(state, Kind::Bracket, None);
            return None;
        }
        _ => {}
    }
    let mut buf = [0; 4];
    let single = known(ch.encode_utf8(&mut buf));
    if is_eq_name {
        while let Some(c) = stream.next() {
            if c == ch {
                break;
            }
        }
    }
    if single.is_none() {
        stream.eat_while(is_variable_char);
    }
    let found_colon = stream.eat_char(':');
    if !stream.eat_char(':') && found_colon {
        stream.eat_while(is_variable_char);
    }
    let might_be_function = stream.looking_at(re!(stream r"[ \t]*\("));
    let word = stream.current();
    let mut found = known(word);
    if might_be_function && found.is_none() {
        found = Some((false, Some("def")));
    }
    if is_in(state, Kind::XmlConstructor) {
        pop(state);
        return Some("variable");
    }
    if word == "element" || word == "attribute" || found.is_some_and(|(axis, _)| axis) {
        push(state, Kind::XmlConstructor, None);
    }
    match found {
        Some((_, style)) => style,
        None => Some("variable"),
    }
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    let mut maybe_nested = false;
    let mut nested = 0;
    while let Some(ch) = stream.next() {
        if ch == ')' && maybe_end {
            if nested > 0 {
                nested -= 1;
            } else {
                pop(state);
                break;
            }
        } else if ch == ':' && maybe_nested {
            nested += 1;
        }
        maybe_end = ch == ':';
        maybe_nested = ch == '(';
    }
    Some("comment")
}

fn start_string(
    stream: &mut Stream,
    state: &mut State,
    quote: char,
    back_to_attribute: bool,
) -> Option<&'static str> {
    let t = Tokenize::String(quote, back_to_attribute);
    push(state, Kind::String, Some(t));
    state.tokenize = t;
    string(stream, state, quote, back_to_attribute)
}

fn string(
    stream: &mut Stream,
    state: &mut State,
    quote: char,
    back_to_attribute: bool,
) -> Option<&'static str> {
    while let Some(ch) = stream.next() {
        if ch == quote {
            pop(state);
            if back_to_attribute {
                state.tokenize = Tokenize::Attribute;
            }
            break;
        } else if stream.peek() == Some('{') && is_in(state, Kind::Attribute) {
            push(state, Kind::CodeBlock, None);
            state.tokenize = Tokenize::Base;
            return Some("string");
        }
    }
    Some("string")
}

fn variable(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if stream.eat_char('"') {
        while let Some(c) = stream.next() {
            if c == '"' {
                break;
            }
        }
        stream.eat_char(':');
    } else {
        stream.eat_while(is_variable_char);
        if !stream.match_str(":=", false, false) {
            stream.eat_char(':');
        }
    }
    stream.eat_while(is_variable_char);
    state.tokenize = Tokenize::Base;
    Some("variable")
}

fn tag(stream: &mut Stream, state: &mut State, close: bool) -> Option<&'static str> {
    stream.eat_space();
    if close && stream.eat_char('>') {
        pop(state);
        state.tokenize = Tokenize::Base;
        return Some("tag");
    }
    if !stream.eat_char('/') {
        push(state, Kind::Tag, Some(Tokenize::Base));
    }
    if !stream.eat_char('>') {
        state.tokenize = Tokenize::Attribute;
        return Some("tag");
    }
    state.tokenize = Tokenize::Base;
    Some("tag")
}

fn attribute(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch == '/' && stream.eat_char('>') {
        if is_in(state, Kind::Attribute) {
            pop(state);
        }
        if is_in(state, Kind::Tag) {
            pop(state);
        }
        return Some("tag");
    }
    if ch == '>' {
        if is_in(state, Kind::Attribute) {
            pop(state);
        }
        return Some("tag");
    }
    if ch == '=' {
        return None;
    }
    if ch == '"' || ch == '\'' {
        return start_string(stream, state, ch, true);
    }
    if !is_in(state, Kind::Attribute) {
        push(state, Kind::Attribute, Some(Tokenize::Attribute));
    }
    stream.eat(|c| c.is_ascii_alphabetic() || c == '_' || c == ':');
    stream.eat_while(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c));
    stream.eat_space();
    if stream.match_str(">", false, false) || stream.match_str("/", false, false) {
        pop(state);
        state.tokenize = Tokenize::Base;
    }
    Some("attribute")
}

/// Reads to `first` followed by `rest`, then goes back to the base reader.
fn until(
    stream: &mut Stream,
    state: &mut State,
    first: char,
    rest: &str,
    style: &'static str,
) -> Option<&'static str> {
    while let Some(ch) = stream.next() {
        if ch == first && stream.match_str(rest, true, false) {
            state.tokenize = Tokenize::Base;
            break;
        }
    }
    Some(style)
}

impl Mode for XQuery {
    type State = State;

    fn start(&self) -> State {
        State {
            tokenize: Tokenize::Base,
            stack: Vec::new(),
        }
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        run(stream, state, state.tokenize)
    }
}
