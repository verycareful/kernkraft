// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Asterisk dial plans, ported from CodeMirror's `asterisk.js`.

use super::{is_space, is_word, re, test, Mode, Stream};

pub(crate) struct Asterisk;

#[derive(Default, Clone)]
pub(crate) struct State {
    block_comment: bool,
    exten_start: bool,
    exten_same: bool,
    exten_include: bool,
    exten_exten: bool,
    exten_priority: bool,
    exten_application: bool,
}

const APPS: &str = " addqueuemember adsiprog aelsub agentlogin agentmonitoroutgoing agi alarmreceiver amd answer authenticate background backgrounddetect bridge busy callcompletioncancel callcompletionrequest celgenuserevent changemonitor chanisavail channelredirect chanspy clearhash confbridge congestion continuewhile controlplayback dahdiacceptr2call dahdibarge dahdiras dahdiscan dahdisendcallreroutingfacility dahdisendkeypadfacility datetime dbdel dbdeltree deadagi dial dictate directory disa dumpchan eagi echo endwhile exec execif execiftime exitwhile extenspy externalivr festival flash followme forkcdr getcpeid gosub gosubif goto gotoif gotoiftime hangup iax2provision ices importvar incomplete ivrdemo jabberjoin jabberleave jabbersend jabbersendgroup jabberstatus jack log macro macroexclusive macroexit macroif mailboxexists meetme meetmeadmin meetmechanneladmin meetmecount milliwatt minivmaccmess minivmdelete minivmgreet minivmmwi minivmnotify minivmrecord mixmonitor monitor morsecode mp3player mset musiconhold nbscat nocdr noop odbc odbcfinish originate ospauth ospfinish osplookup ospnext page park parkandannounce parkedcall pausemonitor pausequeuemember pickup pickupchan playback playtones privacymanager proceeding progress queue queuelog raiseexception read readexten readfile receivefax record removequeuemember resetcdr retrydial return ringing sayalpha saycountedadj saycountednoun saycountpl saydigits saynumber sayphonetic sayunixtime senddtmf sendfax sendimage sendtext sendurl set setamaflags setcallerpres setmusiconhold sipaddheader sipdtmfmode sipremoveheader skel slastation slatrunk sms softhangup speechactivategrammar speechbackground speechcreate speechdeactivategrammar speechdestroy speechloadgrammar speechprocessingsound speechstart speechunloadgrammar stackpop startmusiconhold stopmixmonitor stopmonitor stopmusiconhold stopplaytones system testclient testserver transfer tryexec trysystem unpausemonitor unpausequeuemember userevent verbose vmauthenticate vmsayname voicemail voicemailmain wait waitexten waitfornoise waitforring waitforsilence waitmusiconhold waituntil while zapateller ";

fn basic(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if state.block_comment {
        if ch == '-' && stream.match_str("-;", true, false) {
            state.block_comment = false;
        } else if let Some(at) = stream.rest().find("--;") {
            stream.pos += at + 3;
            state.block_comment = false;
        } else {
            stream.skip_to_end();
        }
        return Some("comment");
    }
    if ch == ';' {
        if stream.match_str("--", true, false) && !stream.match_str("-", false, false) {
            state.block_comment = true;
            return Some("comment");
        }
        stream.skip_to_end();
        return Some("comment");
    }
    if ch == '[' {
        stream.skip_to(']');
        stream.eat_char(']');
        return Some("header");
    }
    if ch == '"' {
        stream.skip_to('"');
        return Some("string");
    }
    if ch == '\'' {
        stream.skip_to('\'');
        return Some("string.special");
    }
    if ch == '#' {
        stream.eat_while(is_word);
        if matches!(stream.current(), "#include" | "#exec") {
            stream.skip_to_end();
            return Some("strong");
        }
    }
    if ch == '$' && stream.peek() == Some('{') {
        stream.skip_to('}');
        stream.eat_char('}');
        return Some("variableName.special");
    }
    stream.eat_while(is_word);
    let cur = stream.current();
    if matches!(cur, "exten" | "same" | "include" | "ignorepat" | "switch") {
        state.exten_start = true;
        match cur {
            "same" => state.exten_same = true,
            "include" | "switch" | "ignorepat" => state.exten_include = true,
            _ => {}
        }
        return Some("atom");
    }
    None
}

impl Mode for Asterisk {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        if state.exten_start {
            stream.eat_while(|c| !is_space(c));
            state.exten_start = false;
            if test(re!(plain r"^=>?$"), stream.current()) {
                state.exten_exten = true;
                return Some("strong");
            }
            stream.skip_to_end();
            return Some("error");
        }
        if state.exten_exten {
            state.exten_exten = false;
            state.exten_priority = true;
            stream.eat_while(|c| c != ',');
            if state.exten_include {
                stream.skip_to_end();
                state.exten_priority = false;
                state.exten_include = false;
            }
            if state.exten_same {
                state.exten_priority = false;
                state.exten_same = false;
                state.exten_application = true;
            }
            return Some("tag");
        }
        if state.exten_priority {
            state.exten_priority = false;
            state.exten_application = true;
            stream.next();
            if state.exten_same {
                return None;
            }
            stream.eat_while(|c| c != ',');
            return Some("number");
        }
        if state.exten_application {
            stream.eat_while(|c| c == ',');
            if stream.current() == "," {
                return None;
            }
            stream.eat_while(is_word);
            let cur = stream.current().to_lowercase();
            state.exten_application = false;
            if APPS.contains(&format!(" {cur} ")) {
                return Some("def");
            }
            return None;
        }
        basic(stream, state)
    }
}
