// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Cypher, ported from CodeMirror's `cypher.js`. The bracket context only feeds indentation,
//! so it is left out.

use super::{re, test, Mode, Stream};

pub(crate) struct Cypher;

const FUNCS: &str = "abs|acos|allShortestPaths|asin|atan|atan2|avg|ceil|coalesce|collect|cos|cot|count|degrees|e|endnode|exp|extract|filter|floor|haversin|head|id|keys|labels|last|left|length|log|log10|lower|ltrim|max|min|node|nodes|percentileCont|percentileDisc|pi|radians|rand|range|reduce|rel|relationship|relationships|replace|reverse|right|round|rtrim|shortestPath|sign|sin|size|split|sqrt|startnode|stdev|stdevp|str|substring|sum|tail|tan|timestamp|toFloat|toInt|toString|trim|type|upper";
const PREDS: &str = "all|and|any|contains|exists|has|in|none|not|or|single|xor";
const KEYWORDS: &str = "as|asc|ascending|assert|by|case|commit|constraint|create|csv|cypher|delete|desc|descending|detach|distinct|drop|else|end|ends|explain|false|fieldterminator|foreach|from|headers|in|index|is|join|limit|load|match|merge|null|on|optional|order|periodic|profile|remove|return|scan|set|skip|start|starts|then|true|union|unique|unwind|using|when|where|with|call|yield";
const SYSTEM_KEYWORDS: &str = "access|active|assign|all|alter|as|catalog|change|copy|create|constraint|constraints|current|database|databases|dbms|default|deny|drop|element|elements|exists|from|grant|graph|graphs|if|index|indexes|label|labels|management|match|name|names|new|node|nodes|not|of|on|or|password|populated|privileges|property|read|relationship|relationships|remove|replace|required|revoke|role|roles|set|show|start|status|stop|suspended|to|traverse|type|types|user|users|with|write";

fn is_operator(c: char) -> bool {
    "*+-<>=&|~%^".contains(c)
}

impl Mode for Cypher {
    type State = ();

    fn start(&self) {}

    fn token(&self, stream: &mut Stream, _state: &mut ()) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        let ch = stream.next()?;
        if ch == '"' {
            stream.match_re(re!(stream r#".*?""#));
            return Some("string");
        }
        if ch == '\'' {
            stream.match_re(re!(stream r".*?'"));
            return Some("string");
        }
        if "{}(),.;[]".contains(ch) {
            return Some("punctuation");
        }
        if ch == '/' && stream.eat_char('/') {
            stream.skip_to_end();
            return Some("comment");
        }
        if is_operator(ch) {
            stream.eat_while(is_operator);
            return None;
        }
        stream.eat_while(|c| c == '_' || c.is_ascii_alphanumeric());
        if stream.eat_char(':') {
            stream.eat_while(|c| c == '_' || c == '-' || c.is_ascii_alphanumeric());
            return Some("atom");
        }
        let word = stream.current();
        if test(re!(plain format!("(?i)^(?:{FUNCS})$")), word) {
            return Some("builtin");
        }
        if test(re!(plain format!("(?i)^(?:{PREDS})$")), word) {
            return Some("def");
        }
        if test(re!(plain format!("(?i)^(?:{KEYWORDS})$")), word)
            || test(re!(plain format!("(?i)^(?:{SYSTEM_KEYWORDS})$")), word)
        {
            return Some("keyword");
        }
        Some("variable")
    }
}
