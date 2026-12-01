// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Environment variables the application sets for itself, kept out of the
//! programs it starts.
//!
//! An application can need a variable in its own process that it must not
//! push onto other programs: a toolkit workaround, for example, that changes
//! how every program built on that toolkit behaves. [`set_own_default`] sets
//! such a variable when the user has not, and records its name in
//! `KERNKRAFT_OWN_VARS` (names separated by `:`). A program started through
//! this crate gets neither the recorded variables nor the record (see
//! [`crate::bundle_env`]). A variable the user set is never recorded, so it
//! reaches started programs as it is.
//!
//! The record travels with the environment, so a process that inherits both
//! (the application restarting itself) still treats the variable as its own.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

/// The variable that names the variables this application set for itself.
pub(crate) const OWN_VARS: &str = "KERNKRAFT_OWN_VARS";

/// Sets `key` to `value` in this process when it is unset, and records it as
/// the application's own so programs started through this crate do not
/// inherit it. A `key` that is already set and not recorded is the user's and
/// is left alone; one already recorded (inherited from the application's own
/// earlier process) stays recorded.
///
/// Changing the environment is only sound while no other thread reads it:
/// call this first thing in `main`, before any thread starts.
pub fn set_own_default(key: &str, value: &str) {
    let vars: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    for (k, v) in own_default(&vars, key, value) {
        std::env::set_var(k, v);
    }
}

/// The variables to set so that `key` is `value` and recorded, given the
/// current `vars`; empty when nothing changes.
fn own_default(vars: &[(OsString, OsString)], key: &str, value: &str) -> Vec<(OsString, OsString)> {
    let get = |name: &str| {
        vars.iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_os_str())
    };
    let record = get(OWN_VARS);
    let recorded = record.is_some_and(|r| names(r).any(|n| n == key.as_bytes()));
    if get(key).is_some() {
        // The user's value, or one recorded by an earlier process of this
        // application: either way it already says what it should.
        return Vec::new();
    }
    let mut out = vec![(OsString::from(key), OsString::from(value))];
    if !recorded {
        let mut list = record.map(OsStr::to_os_string).unwrap_or_default();
        if !list.is_empty() {
            list.push(":");
        }
        list.push(key);
        out.push((OsString::from(OWN_VARS), list));
    }
    out
}

/// The variable names in a `KERNKRAFT_OWN_VARS` value, empty entries skipped.
pub(crate) fn names(record: &OsStr) -> impl Iterator<Item = &[u8]> {
    record
        .as_bytes()
        .split(|b| *b == b':')
        .filter(|n| !n.is_empty())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    const KEY: &str = "WEBKIT_FORCE_VBLANK_TIMER";

    fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }

    fn text(all: &[(OsString, OsString)]) -> Vec<(String, String)> {
        all.iter()
            .map(|(k, v)| {
                (
                    k.to_str().unwrap().to_owned(),
                    v.to_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn an_unset_variable_is_set_and_recorded() {
        let out = text(&own_default(&vars(&[("HOME", "/home/u")]), KEY, "1"));
        assert_eq!(
            out,
            vec![
                (KEY.to_owned(), "1".to_owned()),
                (OWN_VARS.to_owned(), KEY.to_owned())
            ]
        );
    }

    #[test]
    fn a_value_the_user_set_is_left_alone_and_not_recorded() {
        assert!(own_default(&vars(&[(KEY, "0")]), KEY, "1").is_empty());
        assert!(own_default(&vars(&[(KEY, "")]), KEY, "1").is_empty());
    }

    #[test]
    fn an_inherited_own_variable_stays_as_it_is() {
        // A restart inherits both the variable and the record.
        let all = vars(&[(KEY, "1"), (OWN_VARS, KEY)]);
        assert!(own_default(&all, KEY, "1").is_empty());
    }

    #[test]
    fn a_new_name_is_appended_to_an_existing_record() {
        let out = text(&own_default(&vars(&[(OWN_VARS, "A_VAR")]), KEY, "1"));
        assert_eq!(out[1], (OWN_VARS.to_owned(), format!("A_VAR:{KEY}")));
    }

    #[test]
    fn a_recorded_name_whose_variable_is_gone_is_set_again_without_a_second_entry() {
        let out = text(&own_default(&vars(&[(OWN_VARS, KEY)]), KEY, "1"));
        assert_eq!(out, vec![(KEY.to_owned(), "1".to_owned())]);
    }

    #[test]
    fn names_skip_empty_entries() {
        let got: Vec<&[u8]> = names(OsStr::new(":A::B:")).collect();
        assert_eq!(got, vec![b"A".as_slice(), b"B".as_slice()]);
    }
}
