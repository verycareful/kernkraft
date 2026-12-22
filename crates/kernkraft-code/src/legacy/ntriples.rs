// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! N-Triples, ported from CodeMirror's `ntriples.js`. The original also collects the URIs,
//! anchors and nodes it reads; nothing uses them, so they are left out.

use super::{Mode, Stream};

pub(crate) struct NTriples;

#[derive(Default, Clone, Copy, PartialEq)]
enum Location {
    #[default]
    PreSubject,
    WritingSubUri,
    WritingBnodeUri,
    PrePred,
    WritingPredUri,
    PreObj,
    WritingObjUri,
    WritingObjBnode,
    WritingObjLiteral,
    WritingLitLang,
    WritingLitType,
    PostObj,
    Error,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    location: Location,
}

fn transit(state: &mut State, c: char) {
    use Location::*;
    let at = state.location;
    state.location = match (at, c) {
        (PreSubject, '<') => WritingSubUri,
        (PreSubject, '_') => WritingBnodeUri,
        (PrePred, '<') => WritingPredUri,
        (PreObj, '<') => WritingObjUri,
        (PreObj, '_') => WritingObjBnode,
        (PreObj, '"') => WritingObjLiteral,
        (WritingSubUri, '>') => PrePred,
        (WritingBnodeUri, ' ') => PrePred,
        (WritingPredUri, '>') => PreObj,
        (WritingObjUri, '>') => PostObj,
        (WritingObjBnode, ' ') => PostObj,
        (WritingObjLiteral, '"') => PostObj,
        (WritingLitLang, ' ') => PostObj,
        (WritingLitType, '>') => PostObj,
        (WritingObjLiteral, '@') => WritingLitLang,
        (WritingObjLiteral, '^') => WritingLitType,
        (PreSubject | PrePred | PreObj | PostObj, ' ') => at,
        (PostObj, '.') => PreSubject,
        _ => Error,
    };
}

impl Mode for NTriples {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        let ch = stream.next()?;
        match ch {
            '<' => {
                transit(state, ch);
                stream.eat_while(|c| c != '#' && c != '>');
                if stream.peek() == Some('#') {
                    return Some("variable");
                }
                stream.next();
                transit(state, '>');
                Some("variable")
            }
            '#' => {
                stream.eat_while(|c| c != '>' && c != ' ');
                Some("url")
            }
            '>' => {
                transit(state, '>');
                Some("variable")
            }
            '_' => {
                transit(state, ch);
                stream.eat_while(|c| c != ' ');
                stream.next();
                transit(state, ' ');
                Some("builtin")
            }
            '"' => {
                transit(state, ch);
                stream.eat_while(|c| c != '"');
                stream.next();
                if stream.peek() != Some('@') && stream.peek() != Some('^') {
                    transit(state, '"');
                }
                Some("string")
            }
            '@' => {
                transit(state, '@');
                stream.eat_while(|c| c != ' ');
                stream.next();
                transit(state, ' ');
                Some("string.special")
            }
            '^' => {
                stream.next();
                transit(state, '^');
                stream.eat_while(|c| c != '>');
                stream.next();
                transit(state, '>');
                Some("variable")
            }
            ' ' | '.' => {
                transit(state, ch);
                None
            }
            _ => None,
        }
    }
}
