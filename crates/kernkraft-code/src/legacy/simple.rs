// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! CodeMirror's `simple-mode.js`: a mode written as states of regular-expression rules, as
//! Factor and WebAssembly are. Indentation rules are left out.

use std::sync::OnceLock;

use fancy_regex::Regex;

use super::{Mode, Stream};

/// One rule: a pattern at the reading position, its style or one style per group, and the
/// state it moves to.
pub(crate) struct Rule {
    pub(crate) regex: &'static str,
    /// One style for the whole match, or with more than one, a style per group (the first
    /// for group 1).
    pub(crate) token: &'static [Option<&'static str>],
    pub(crate) next: Option<&'static str>,
    pub(crate) push: Option<&'static str>,
    pub(crate) pop: bool,
}

impl Rule {
    pub(crate) const fn new(regex: &'static str, token: &'static [Option<&'static str>]) -> Self {
        Self {
            regex,
            token,
            next: None,
            push: None,
            pop: false,
        }
    }

    pub(crate) const fn next(mut self, state: &'static str) -> Self {
        self.next = Some(state);
        self
    }
}

/// A mode made of named states; the first is where a file starts.
pub(crate) struct SimpleMode {
    pub(crate) states: &'static [(&'static str, &'static [Rule])],
    pub(crate) compiled: OnceLock<Vec<Vec<Option<Regex>>>>,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    state: usize,
    /// Tokens still to give from a match with several groups: where each starts and ends on
    /// the line, and its style.
    pending: Vec<(usize, usize, Option<&'static str>)>,
    stack: Vec<usize>,
}

impl SimpleMode {
    fn regexes(&self) -> &Vec<Vec<Option<Regex>>> {
        self.compiled.get_or_init(|| {
            self.states
                .iter()
                .map(|(_, rules)| {
                    rules
                        .iter()
                        .map(|r| Regex::new(&format!("^(?:{})", r.regex)).ok())
                        .collect()
                })
                .collect()
        })
    }

    fn index(&self, name: &str) -> usize {
        self.states
            .iter()
            .position(|(n, _)| *n == name)
            .unwrap_or(0)
    }
}

impl Mode for SimpleMode {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        // Tokens left from a match on an earlier line are stale.
        if stream.pos == 0 {
            state.pending.clear();
        }
        if let Some(&(start, end, token)) = state.pending.first() {
            let len = stream.string.len();
            // Text between two groups is left plain.
            if stream.pos < start {
                stream.pos = start.min(len);
                return None;
            }
            state.pending.remove(0);
            stream.pos = end.min(len).max(stream.pos);
            return token;
        }
        let regexes = self.regexes();
        let (_, rules) = self.states[state.state];
        for (i, rule) in rules.iter().enumerate() {
            let Some(caps) = stream.match_re(regexes[state.state][i].as_ref()) else {
                continue;
            };
            if let Some(next) = rule.next {
                state.state = self.index(next);
            } else if let Some(push) = rule.push {
                state.stack.push(state.state);
                state.state = self.index(push);
            } else if rule.pop {
                if let Some(back) = state.stack.pop() {
                    state.state = back;
                }
            }
            if caps.len() > 2 && rule.token.len() > 1 {
                // Group positions are from the start of the match; the stream has moved past
                // the whole of it.
                let whole = caps.get(0).map_or(0, |m| m.end());
                let base = stream.pos - whole;
                state.pending.clear();
                for j in 2..caps.len() {
                    if let Some(m) = caps.get(j) {
                        if !m.as_str().is_empty() {
                            state.pending.push((
                                base + m.start(),
                                base + m.end(),
                                rule.token.get(j - 1).copied().flatten(),
                            ));
                        }
                    }
                }
                stream.pos = base + caps.get(1).map_or(0, |m| m.end());
                return rule.token.first().copied().flatten();
            }
            return rule.token.first().copied().flatten();
        }
        stream.next();
        None
    }
}
