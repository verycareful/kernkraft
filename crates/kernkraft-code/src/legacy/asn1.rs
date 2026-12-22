// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! ASN.1, ported from CodeMirror's `asn1.js` with its default word lists. As in the original,
//! the status words (current, deprecated and so on) show as comments. The context stack only
//! feeds indentation, so it is left out.

use super::{is_word, Mode, Stream};

pub(crate) struct Asn1;

#[derive(Default, Clone)]
pub(crate) struct State {
    quote: Option<char>,
}

const KEYWORDS: &str = " DEFINITIONS OBJECTS IF DERIVED INFORMATION ACTION REPLY ANY NAMED CHARACTERIZED BEHAVIOUR REGISTERED WITH AS IDENTIFIED CONSTRAINED BY PRESENT BEGIN IMPORTS FROM UNITS SYNTAX MIN-ACCESS MAX-ACCESS MINACCESS MAXACCESS REVISION STATUS DESCRIPTION SEQUENCE SET COMPONENTS OF CHOICE DistinguishedName ENUMERATED SIZE MODULE END INDEX AUGMENTS EXTENSIBILITY IMPLIED EXPORTS ";
const CMIP_VERBS: &str = " ACTIONS ADD GET NOTIFICATIONS REPLACE REMOVE ";
const COMPARE_TYPES: &str = " OPTIONAL DEFAULT MANAGED MODULE-TYPE MODULE_IDENTITY MODULE-COMPLIANCE OBJECT-TYPE OBJECT-IDENTITY OBJECT-COMPLIANCE MODE CONFIRMED CONDITIONAL SUBORDINATE SUPERIOR CLASS TRUE FALSE NULL TEXTUAL-CONVENTION ";
const STATUS: &str = " current deprecated mandatory obsolete ";
const TAGS: &str = " APPLICATION AUTOMATIC EXPLICIT IMPLICIT PRIVATE TAGS UNIVERSAL ";
const STORAGE: &str = " BOOLEAN INTEGER OBJECT IDENTIFIER BIT OCTET STRING UTCTime InterfaceIndex IANAifType CMIP-Attribute REAL PACKAGE PACKAGES IpAddress PhysAddress NetworkAddress BITS BMPString TimeStamp TimeTicks TruthValue RowStatus DisplayString GeneralString GraphicString IA5String NumericString PrintableString SnmpAdminString TeletexString UTF8String VideotexString VisibleString StringStore ISO646String T61String UniversalString Unsigned32 Integer32 Gauge Gauge32 Counter Counter32 Counter64 ";
const MODIFIER: &str = " ATTRIBUTE ATTRIBUTES MANDATORY-GROUP MANDATORY-GROUPS GROUP GROUPS ELEMENTS EQUALITY ORDERING SUBSTRINGS DEFINED ";
const ACCESS_TYPES: &str =
    " not-accessible accessible-for-notify read-only read-create read-write ";

fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

fn string(stream: &mut Stream, state: &mut State, quote: char) -> Option<&'static str> {
    let mut escaped = false;
    while let Some(next) = stream.next() {
        if next == quote && !escaped {
            if stream
                .peek()
                .is_some_and(|c| matches!(c.to_ascii_lowercase(), 'b' | 'h' | 'o'))
            {
                stream.next();
            }
            state.quote = None;
            break;
        }
        escaped = !escaped && next == '\\';
    }
    Some("string")
}

impl Mode for Asn1 {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        if let Some(q) = state.quote {
            return string(stream, state, q);
        }
        let ch = stream.next()?;
        if ch == '"' || ch == '\'' {
            state.quote = Some(ch);
            return string(stream, state, ch);
        }
        if "[](){}:=,;".contains(ch) {
            return Some("punctuation");
        }
        if ch == '-' && stream.eat_char('-') {
            stream.skip_to_end();
            return Some("comment");
        }
        if ch.is_ascii_digit() {
            stream.eat_while(|c| is_word(c) || c == '.');
            return Some("number");
        }
        if ch == '|' || ch == '^' {
            stream.eat_while(|c| c == '|' || c == '^');
            return Some("operator");
        }
        stream.eat_while(|c| is_word(c) || c == '-');
        let cur = stream.current();
        Some(if listed(KEYWORDS, cur) {
            "keyword"
        } else if listed(CMIP_VERBS, cur) {
            "variableName"
        } else if listed(COMPARE_TYPES, cur) {
            "atom"
        } else if listed(STATUS, cur) {
            "comment"
        } else if listed(TAGS, cur) {
            "typeName"
        } else if listed(STORAGE, cur) || listed(MODIFIER, cur) || listed(ACCESS_TYPES, cur) {
            "modifier"
        } else {
            "variableName"
        })
    }
}
