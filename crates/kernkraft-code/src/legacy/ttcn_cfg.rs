// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! TTCN-3 configuration files, ported from CodeMirror's `ttcn-cfg.js`. The context stack
//! only feeds indentation, so it is left out.

use super::{is_word, Mode, Stream};

pub(crate) struct TtcnCfg;

#[derive(Default, Clone)]
pub(crate) struct State {
    quote: Option<char>,
}

const KEYWORDS: &str = " Yes No LogFile FileMask ConsoleMask AppendFile TimeStampFormat LogEventTypes SourceInfoFormat LogEntityName LogSourceInfo DiskFullAction LogFileNumber LogFileSize MatchingHints Detailed Compact SubCategories Stack Single None Seconds DateTime Time Stop Error Retry Delete TCPPort KillTimer NumHCs UnixSocketsEnabled LocalAddress ";
const MASK_OPTIONS: &str = " TTCN_EXECUTOR TTCN_ERROR TTCN_WARNING TTCN_PORTEVENT TTCN_TIMEROP TTCN_VERDICTOP TTCN_DEFAULTOP TTCN_TESTCASE TTCN_ACTION TTCN_USER TTCN_FUNCTION TTCN_STATISTICS TTCN_PARALLEL TTCN_MATCHING TTCN_DEBUG EXECUTOR ERROR WARNING PORTEVENT TIMEROP VERDICTOP DEFAULTOP TESTCASE ACTION USER FUNCTION STATISTICS PARALLEL MATCHING DEBUG LOG_ALL LOG_NOTHING ACTION_UNQUALIFIED DEBUG_ENCDEC DEBUG_TESTPORT DEBUG_UNQUALIFIED DEFAULTOP_ACTIVATE DEFAULTOP_DEACTIVATE DEFAULTOP_EXIT DEFAULTOP_UNQUALIFIED ERROR_UNQUALIFIED EXECUTOR_COMPONENT EXECUTOR_CONFIGDATA EXECUTOR_EXTCOMMAND EXECUTOR_LOGOPTIONS EXECUTOR_RUNTIME EXECUTOR_UNQUALIFIED FUNCTION_RND FUNCTION_UNQUALIFIED MATCHING_DONE MATCHING_MCSUCCESS MATCHING_MCUNSUCC MATCHING_MMSUCCESS MATCHING_MMUNSUCC MATCHING_PCSUCCESS MATCHING_PCUNSUCC MATCHING_PMSUCCESS MATCHING_PMUNSUCC MATCHING_PROBLEM MATCHING_TIMEOUT MATCHING_UNQUALIFIED PARALLEL_PORTCONN PARALLEL_PORTMAP PARALLEL_PTC PARALLEL_UNQUALIFIED PORTEVENT_DUALRECV PORTEVENT_DUALSEND PORTEVENT_MCRECV PORTEVENT_MCSEND PORTEVENT_MMRECV PORTEVENT_MMSEND PORTEVENT_MQUEUE PORTEVENT_PCIN PORTEVENT_PCOUT PORTEVENT_PMIN PORTEVENT_PMOUT PORTEVENT_PQUEUE PORTEVENT_STATE PORTEVENT_UNQUALIFIED STATISTICS_UNQUALIFIED STATISTICS_VERDICT TESTCASE_FINISH TESTCASE_START TESTCASE_UNQUALIFIED TIMEROP_GUARD TIMEROP_READ TIMEROP_START TIMEROP_STOP TIMEROP_TIMEOUT TIMEROP_UNQUALIFIED USER_UNQUALIFIED VERDICTOP_FINAL VERDICTOP_GETVERDICT VERDICTOP_SETVERDICT VERDICTOP_UNQUALIFIED WARNING_UNQUALIFIED ";
const EXTERNAL_COMMANDS: &str = " BeginControlPart EndControlPart BeginTestCase EndTestCase ";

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

impl Mode for TtcnCfg {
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
        if ch == ':' || ch == '=' {
            return Some("punctuation");
        }
        if ch == '#' {
            stream.skip_to_end();
            return Some("comment");
        }
        if ch.is_ascii_digit() {
            stream.eat_while(|c| is_word(c) || c == '.');
            return Some("number");
        }
        if ch == '|' {
            stream.eat_while(|c| c == '|');
            return Some("operator");
        }
        if ch == '[' {
            stream.eat_while(|c| is_word(c) || c == ']');
            return Some("number");
        }
        stream.eat_while(|c| is_word(c) || c == '$');
        let cur = stream.current();
        Some(if listed(KEYWORDS, cur) {
            "keyword"
        } else if listed(MASK_OPTIONS, cur) {
            "atom"
        } else if listed(EXTERNAL_COMMANDS, cur) {
            "deleted"
        } else {
            "variable"
        })
    }
}
