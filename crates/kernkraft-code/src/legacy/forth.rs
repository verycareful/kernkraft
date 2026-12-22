// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Forth, ported from CodeMirror's `forth.js`.

use super::{re, Mode, Stream};

pub(crate) struct Forth;

#[derive(Default, Clone)]
pub(crate) struct State {
    compiling: bool,
    /// Words this file defines, upper-cased.
    words: Vec<String>,
}

const CORE: &str = " INVERT AND OR XOR 2* 2/ LSHIFT RSHIFT 0= = 0< < > U< MIN MAX 2DROP 2DUP 2OVER 2SWAP ?DUP DEPTH DROP DUP OVER ROT SWAP >R R> R@ + - 1+ 1- ABS NEGATE S>D * M* UM* FM/MOD SM/REM UM/MOD */ */MOD / /MOD MOD HERE , @ ! CELL+ CELLS C, C@ C! CHARS 2@ 2! ALIGN ALIGNED +! ALLOT CHAR [CHAR] [ ] BL FIND EXECUTE IMMEDIATE COUNT LITERAL STATE ; DOES> >BODY EVALUATE SOURCE >IN <# # #S #> HOLD SIGN BASE >NUMBER HEX DECIMAL FILL MOVE . CR EMIT SPACE SPACES TYPE U. .R U.R ACCEPT TRUE FALSE <> U> 0<> 0> NIP TUCK ROLL PICK 2>R 2R@ 2R> WITHIN UNUSED MARKER I J TO COMPILE, [COMPILE] SAVE-INPUT RESTORE-INPUT PAD ERASE 2LITERAL DNEGATE D- D+ D0< D0= D2* D2/ D< D= DMAX DMIN D>S DABS M+ M*/ D. D.R 2ROT DU< CATCH THROW FREE RESIZE ALLOCATE CS-PICK CS-ROLL GET-CURRENT SET-CURRENT FORTH-WORDLIST GET-ORDER SET-ORDER PREVIOUS SEARCH-WORDLIST WORDLIST FIND ALSO ONLY FORTH DEFINITIONS ORDER -TRAILING /STRING SEARCH COMPARE CMOVE CMOVE> BLANK SLITERAL ";
const IMMEDIATE: &str = " IF ELSE THEN BEGIN WHILE REPEAT UNTIL RECURSE [IF] [ELSE] [THEN] ?DO DO LOOP +LOOP UNLOOP LEAVE EXIT AGAIN CASE OF ENDOF ENDCASE ";

fn listed(list: &str, word: &str) -> bool {
    list.contains(&format!(" {} ", word.to_uppercase()))
}

/// Whether JavaScript's `Number(word)` would give a number.
fn is_number(word: &str) -> bool {
    let w = word.trim();
    let lower = w.to_ascii_lowercase();
    let digits = |s: &str, radix: u32| !s.is_empty() && s.chars().all(|c| c.is_digit(radix));
    if let Some(h) = lower.strip_prefix("0x") {
        return digits(h, 16);
    }
    if let Some(o) = lower.strip_prefix("0o") {
        return digits(o, 8);
    }
    if let Some(b) = lower.strip_prefix("0b") {
        return digits(b, 2);
    }
    let unsigned = w.trim_start_matches(['+', '-']);
    matches!(unsigned, "Infinity")
        || (unsigned.chars().any(|c| c.is_ascii_digit())
            && unsigned
                .chars()
                .all(|c| c.is_ascii_digit() || ".eE+-".contains(c))
            && w.parse::<f64>().is_ok())
}

impl Mode for Forth {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        if !state.compiling {
            if stream
                .match_re(re!(stream r"(?i)(\]|:NONAME)(\s|$)"))
                .is_some()
            {
                state.compiling = true;
                return Some("builtin");
            }
            if let Some(m) = stream.match_re(re!(stream r"(:)\s+(\S+)(\s|$)+")) {
                state
                    .words
                    .push(m.get(2).map_or("", |g| g.as_str()).to_uppercase());
                state.compiling = true;
                return Some("def");
            }
            let defining = r"(?i)(VARIABLE|2VARIABLE|CONSTANT|2CONSTANT|CREATE|POSTPONE|VALUE|WORD)\s+(\S+)(\s|$)+";
            if let Some(m) = stream.match_re(re!(stream defining)) {
                state
                    .words
                    .push(m.get(2).map_or("", |g| g.as_str()).to_uppercase());
                return Some("def");
            }
            if stream
                .match_re(re!(stream r"('|\['\])\s+(\S+)(\s|$)+"))
                .is_some()
            {
                return Some("builtin");
            }
        } else {
            if stream.match_re(re!(stream r"(;|\[)(\s)")).is_some() {
                state.compiling = false;
                stream.backup(1);
                return Some("builtin");
            }
            if stream.match_re(re!(stream r"(;|\[)($)")).is_some() {
                state.compiling = false;
                return Some("builtin");
            }
            if stream
                .match_re(re!(stream r"(POSTPONE)\s+\S+(\s|$)+"))
                .is_some()
            {
                return Some("builtin");
            }
        }
        let m = stream.match_re(re!(stream r"(\S+)(\s+|$)"))?;
        let word = m.get(1).map_or("", |g| g.as_str());
        if state.words.iter().any(|w| *w == word.to_uppercase()) {
            return Some("variable");
        }
        if word == "\\" {
            stream.skip_to_end();
            return Some("comment");
        }
        if listed(CORE, word) {
            return Some("builtin");
        }
        if listed(IMMEDIATE, word) {
            return Some("keyword");
        }
        match word {
            "(" => {
                stream.eat_while(|c| c != ')');
                stream.eat_char(')');
                Some("comment")
            }
            ".(" => {
                stream.eat_while(|c| c != ')');
                stream.eat_char(')');
                Some("string")
            }
            "S\"" | ".\"" | "C\"" => {
                stream.eat_while(|c| c != '"');
                stream.eat_char('"');
                Some("string")
            }
            w if is_number(w) => Some("number"),
            _ => Some("atom"),
        }
    }
}
