// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! RPM spec files and changes files, ported from CodeMirror's `rpm.js`.

use super::{re, Mode, Stream};

pub(crate) struct Changes;

impl Mode for Changes {
    type State = ();

    fn start(&self) {}

    fn token(&self, stream: &mut Stream, _state: &mut ()) -> Option<&'static str> {
        if stream.sol() {
            if stream.match_re(re!(stream r"-+$")).is_some() {
                return Some("tag");
            }
            let header = r"(Mon|Tue|Wed|Thu|Fri|Sat|Sun) (Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)  ?\d{1,2} \d{2}:\d{2}(:\d{2})? [A-Z]{3,4} \d{4} - ";
            if stream.match_re(re!(stream header)).is_some() {
                return Some("tag");
            }
        }
        if stream.match_re(re!(stream r"[\w+.-]+@[\w.-]+")).is_some() {
            return Some("string");
        }
        stream.next();
        None
    }
}

pub(crate) struct Spec;

#[derive(Default, Clone)]
pub(crate) struct SpecState {
    control_flow: bool,
    macro_parameters: bool,
}

impl Mode for Spec {
    type State = SpecState;

    fn start(&self) -> SpecState {
        SpecState::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut SpecState) -> Option<&'static str> {
        if stream.peek() == Some('#') {
            stream.skip_to_end();
            return Some("comment");
        }
        if stream.sol() {
            if stream.match_re(re!(stream r"[a-zA-Z0-9()]+:")).is_some() {
                return Some("header");
            }
            let section = r"%(debug_package|package|description|prep|build|install|files|clean|changelog|preinstall|preun|postinstall|postun|pretrans|posttrans|pre|post|triggerin|triggerun|verifyscript|check|triggerpostun|triggerprein|trigger)";
            if stream.match_re(re!(stream section)).is_some() {
                return Some("atom");
            }
        }
        if stream.match_re(re!(stream r"\$\w+")).is_some()
            || stream.match_re(re!(stream r"\$\{\w+\}")).is_some()
        {
            return Some("def");
        }
        if stream.match_re(re!(stream r"%(else|endif)")).is_some() {
            return Some("keyword");
        }
        if stream
            .match_re(re!(stream r"%(ifnarch|ifarch|if)"))
            .is_some()
        {
            state.control_flow = true;
            return Some("keyword");
        }
        if state.control_flow {
            if stream
                .match_re(re!(stream r"(!|\?|<=|<|>=|>|==|&&|\|\|)"))
                .is_some()
            {
                return Some("operator");
            }
            if stream.match_re(re!(stream r"(\d+)")).is_some() {
                return Some("number");
            }
            if stream.eol() {
                state.control_flow = false;
            }
        }
        let arch = r"(i386|i586|i686|x86_64|ppc64le|ppc64|ppc|ia64|s390x|s390|sparc64|sparcv9|sparc|noarch|alphaev6|alpha|hppa|mipsel)";
        if stream.match_re(re!(stream arch)).is_some() {
            if stream.eol() {
                state.control_flow = false;
            }
            return Some("number");
        }
        if stream.match_re(re!(stream r"%[\w]+")).is_some() {
            if stream.match_str("(", true, false) {
                state.macro_parameters = true;
            }
            return Some("keyword");
        }
        if state.macro_parameters {
            if stream.match_re(re!(stream r"\d+")).is_some() {
                return Some("number");
            }
            if stream.match_str(")", true, false) {
                state.macro_parameters = false;
                return Some("keyword");
            }
        }
        if stream.match_re(re!(stream r"%\{\??[\w \-:!]+\}")).is_some() {
            if stream.eol() {
                state.control_flow = false;
            }
            return Some("def");
        }
        stream.next();
        None
    }
}
