// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! MscGen, MsGenny and Xù, ported from CodeMirror's `mscgen.js`. The original keeps "inside
//! an attribute list" on the shared language settings; here it is part of each file's state.

use fancy_regex::Regex;

use super::{re, Mode, Stream};

pub(crate) struct Mscgen {
    keywords: Option<Option<&'static Regex>>,
    options: Option<&'static Regex>,
    constants: Option<&'static Regex>,
    attributes: Option<Option<&'static Regex>>,
    arcs_words: Option<&'static Regex>,
}

const ARCS_OTHERS: &str = r"(?i)\|\|\||\.\.\.|---|--|<->|==|<<=>>|<=>|\.\.|<<>>|::|<:>|->|=>>|=>|>>|:>|<-|<<=|<=|<<|<:|x-|-x";
const OPTIONS: &str = "hscale|width|arcgradient|wordwraparcs";
const OPTIONS_MORE: &str = "hscale|width|arcgradient|wordwraparcs|wordwrapentities|watermark";
const ATTRIBUTES: &str = "label|idurl|id|url|linecolor|linecolour|textcolor|textcolour|textbgcolor|textbgcolour|arclinecolor|arclinecolour|arctextcolor|arctextcolour|arctextbgcolor|arctextbgcolour|arcskip";
const ARCS_WORDS: &str = "note|abox|rbox|box";
const ARCS_WORDS_MORE: &str = "note|abox|rbox|box|alt|else|opt|break|par|seq|strict|neg|critical|ignore|consider|assert|loop|ref|exc";

pub(crate) fn mscgen() -> Mscgen {
    Mscgen {
        keywords: Some(re!(stream r"(?i)\b(msc)\b")),
        options: re!(stream format!(r"(?i)\b({OPTIONS})\b")),
        constants: re!(stream r"(?i)true|false|on|off"),
        attributes: Some(re!(stream format!(r"(?i)\b({ATTRIBUTES})\b"))),
        arcs_words: re!(stream format!(r"(?i)\b({ARCS_WORDS})\b")),
    }
}

pub(crate) fn msgenny() -> Mscgen {
    Mscgen {
        keywords: None,
        options: re!(stream format!(r"(?i)\b({OPTIONS_MORE})\b")),
        constants: re!(stream r"(?i)true|false|on|off|auto"),
        attributes: None,
        arcs_words: re!(stream format!(r"(?i)\b({ARCS_WORDS_MORE})\b")),
    }
}

pub(crate) fn xu() -> Mscgen {
    Mscgen {
        keywords: Some(re!(stream r"(?i)\b(msc|xu)\b")),
        options: re!(stream format!(r"(?i)\b({OPTIONS_MORE})\b")),
        constants: re!(stream r"(?i)true|false|on|off|auto"),
        attributes: Some(re!(stream format!(
            r"(?i)\b({ATTRIBUTES}|title|deactivate|activate|activation)\b"
        ))),
        arcs_words: re!(stream format!(r"(?i)\b({ARCS_WORDS_MORE})\b")),
    }
}

#[derive(Default, Clone)]
pub(crate) struct State {
    in_comment: bool,
    in_string: bool,
    in_attribute_list: bool,
}

impl Mode for Mscgen {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.match_re(re!(stream r"\{|\}")).is_some() {
            return Some("bracket");
        }
        if !state.in_comment {
            if stream.match_re(re!(stream r"/\*[^*/]*")).is_some() {
                state.in_comment = true;
                return Some("comment");
            }
            if stream.match_re(re!(stream r"//|#")).is_some() {
                stream.skip_to_end();
                return Some("comment");
            }
        }
        if state.in_comment {
            if stream.match_re(re!(stream r"[^*/]*\*/")).is_some() {
                state.in_comment = false;
            } else {
                stream.skip_to_end();
            }
            return Some("comment");
        }
        if !state.in_string && stream.match_re(re!(stream r#""(\\"|[^"])*"#)).is_some() {
            state.in_string = true;
            return Some("string");
        }
        if state.in_string {
            if stream.match_re(re!(stream r#"[^"]*""#)).is_some() {
                state.in_string = false;
            } else {
                stream.skip_to_end();
            }
            return Some("string");
        }
        if let Some(keywords) = self.keywords {
            if stream.match_re(keywords).is_some() {
                return Some("keyword");
            }
        }
        if stream.match_re(self.options).is_some()
            || stream.match_re(self.arcs_words).is_some()
            || stream.match_re(re!(stream ARCS_OTHERS)).is_some()
        {
            return Some("keyword");
        }
        if stream.match_str("=", true, true) {
            return Some("operator");
        }
        if stream.match_re(self.constants).is_some() {
            return Some("variable");
        }
        if !state.in_attribute_list
            && self.attributes.is_some()
            && stream.match_str("[", true, true)
        {
            state.in_attribute_list = true;
            return Some("bracket");
        }
        if state.in_attribute_list {
            if let Some(attributes) = self.attributes {
                if stream.match_re(attributes).is_some() {
                    return Some("attribute");
                }
            }
            if stream.match_str("]", true, true) {
                state.in_attribute_list = false;
                return Some("bracket");
            }
        }
        stream.next();
        None
    }
}
