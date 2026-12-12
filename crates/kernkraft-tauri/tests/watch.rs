// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Folder watching: `dir-changed` once per burst, with the renames inside
//! the folder; `dir-gone` when the folder itself goes away.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use common::{env, w, Env};
use kernkraft_tauri::{DEBOUNCE_MS, EVENT_DIR_CHANGED, EVENT_DIR_GONE, MAX_RENAMES};
use serde_json::Value;

#[test]
fn watch_dir_changed_debounced() {
    let e = env();
    let dir = e.dir("watched");
    e.kk.watch_dir("tab-1".into(), w(&dir), None).unwrap();

    // A burst: many changes in quick succession.
    for i in 0..50 {
        fs::write(dir.join(format!("f{i}")), "x").unwrap();
    }
    let last_change = Instant::now();

    let event = e.next_event();
    assert_eq!(event.name, EVENT_DIR_CHANGED);
    assert_eq!(event.payload, serde_json::json!({"key": "tab-1"}));
    // The event waits for the burst to go quiet for the debounce time.
    assert!(event.at.duration_since(last_change) >= Duration::from_millis(DEBOUNCE_MS));
    // One event for the whole burst: nothing follows it once the folder is
    // quiet for several debounce periods.
    assert_eq!(
        e.events
            .recv_timeout(Duration::from_millis(DEBOUNCE_MS * 4))
            .err(),
        Some(RecvTimeoutError::Timeout)
    );

    e.kk.unwatch_dir("tab-1").unwrap();
    fs::write(dir.join("after"), "x").unwrap();
    assert_eq!(
        e.events
            .recv_timeout(Duration::from_millis(DEBOUNCE_MS * 4))
            .err(),
        Some(RecvTimeoutError::Timeout)
    );
    assert_eq!(e.kk.unwatch_dir("tab-1").unwrap_err().kind, "UnknownWatch");
}

#[test]
fn watch_dir_gone_on_rmdir() {
    let e = env();
    let dir = e.dir("watched");
    e.kk.watch_dir("tab-1".into(), w(&dir), None).unwrap();
    fs::remove_dir(&dir).unwrap();

    let event = loop {
        let ev = e.next_event();
        if ev.name == EVENT_DIR_GONE {
            break ev;
        }
    };
    assert_eq!(event.payload, serde_json::json!({"key": "tab-1"}));
    // The watch stays registered until the UI drops it.
    e.kk.unwatch_dir("tab-1").unwrap();
}

#[test]
fn watch_dir_gone_on_move_away() {
    let e = env();
    let dir = e.dir("watched");
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    fs::rename(&dir, e.base.join("elsewhere")).unwrap();
    let event = loop {
        let ev = e.next_event();
        if ev.name == EVENT_DIR_GONE {
            break ev;
        }
    };
    assert_eq!(event.payload["key"], "k");
}

#[test]
fn watch_dir_refuses_a_file_and_a_missing_path() {
    let e = env();
    let file = e.base.join("file");
    fs::write(&file, "").unwrap();
    assert_eq!(
        e.kk.watch_dir("k".into(), w(&file), None).unwrap_err().kind,
        "Watch"
    );
    assert_eq!(
        e.kk.watch_dir("k".into(), w(&e.base.join("missing")), None)
            .unwrap_err()
            .kind,
        "NotFound"
    );
}

#[test]
fn rewatching_a_key_replaces_the_watch() {
    let e = env();
    let first = e.dir("first");
    let second = e.dir("second");
    e.kk.watch_dir("k".into(), w(&first), None).unwrap();
    e.kk.watch_dir("k".into(), w(&second), None).unwrap();
    fs::write(first.join("ignored"), "").unwrap();
    fs::write(second.join("seen"), "").unwrap();
    let event = e.next_event();
    assert_eq!(event.name, EVENT_DIR_CHANGED);
    assert_eq!(
        e.events
            .recv_timeout(Duration::from_millis(DEBOUNCE_MS * 4))
            .err(),
        Some(RecvTimeoutError::Timeout)
    );
}

#[test]
fn renaming_a_parent_sends_no_event() {
    // The watch follows the folder itself; a rename above it changes only
    // the path, which the view finds out from its next listing.
    let e = env();
    let child = e.dir("parent/child");
    e.kk.watch_dir("k".into(), w(&child), None).unwrap();
    fs::rename(e.base.join("parent"), e.base.join("renamed")).unwrap();
    assert_eq!(
        e.events
            .recv_timeout(Duration::from_millis(DEBOUNCE_MS * 4))
            .err(),
        Some(RecvTimeoutError::Timeout)
    );
    assert_eq!(
        e.kk.list_dir(w(&child), false).unwrap_err().kind,
        "NotFound"
    );
}

/// Every `dir-changed` until the folder has been quiet for several debounce
/// periods.
fn changes_until_quiet(e: &Env) -> Vec<Value> {
    let mut seen = Vec::new();
    while let Ok(ev) = e
        .events
        .recv_timeout(Duration::from_millis(DEBOUNCE_MS * 4))
    {
        assert_eq!(ev.name, EVENT_DIR_CHANGED);
        seen.push(ev.payload);
    }
    seen
}

/// The `renamed` pairs of `events`, in order.
fn renamed(events: &[Value]) -> Vec<Value> {
    events
        .iter()
        .filter_map(|p| p.get("renamed"))
        .flat_map(|r| r.as_array().unwrap().clone())
        .collect()
}

fn pair(from: &std::path::Path, to: &std::path::Path) -> Value {
    serde_json::json!([w(from), w(to)])
}

#[test]
fn a_rename_in_the_folder_is_reported_as_its_two_names() {
    let e = env();
    let dir = e.dir("watched");
    fs::write(dir.join("a"), "x").unwrap();
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    fs::rename(dir.join("a"), dir.join("b")).unwrap();

    let events = changes_until_quiet(&e);
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0],
        serde_json::json!({"key": "k", "renamed": [pair(&dir.join("a"), &dir.join("b"))]})
    );
}

#[test]
fn a_move_out_of_or_into_the_folder_is_a_plain_change() {
    let e = env();
    let dir = e.dir("watched");
    let elsewhere = e.dir("elsewhere");
    fs::write(dir.join("out"), "x").unwrap();
    fs::write(elsewhere.join("in"), "x").unwrap();
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    fs::rename(dir.join("out"), elsewhere.join("out")).unwrap();
    fs::rename(elsewhere.join("in"), dir.join("in")).unwrap();

    let events = changes_until_quiet(&e);
    assert!(!events.is_empty());
    for payload in events {
        assert_eq!(payload, serde_json::json!({"key": "k"}));
    }
}

#[test]
fn a_rename_chain_in_one_burst_gives_every_pair_in_order() {
    let e = env();
    let dir = e.dir("watched");
    fs::write(dir.join("a"), "x").unwrap();
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    fs::rename(dir.join("a"), dir.join("b")).unwrap();
    fs::rename(dir.join("b"), dir.join("c")).unwrap();

    let events = changes_until_quiet(&e);
    assert_eq!(
        renamed(&events),
        vec![
            pair(&dir.join("a"), &dir.join("b")),
            pair(&dir.join("b"), &dir.join("c")),
        ]
    );
    assert!(events.iter().all(|p| p.get("renamed_overflow").is_none()));
}

#[test]
fn renames_past_the_cap_set_renamed_overflow() {
    let e = env();
    let dir = e.dir("watched");
    let count = MAX_RENAMES + 1;
    for i in 0..count {
        fs::write(dir.join(format!("f{i}")), "").unwrap();
    }
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    for i in 0..count {
        fs::rename(dir.join(format!("f{i}")), dir.join(format!("g{i}"))).unwrap();
    }

    let events = changes_until_quiet(&e);
    // One burst: the renames take far less than the longest a burst is
    // held back. Each MOVED_FROM and MOVED_TO pair is found even where a
    // read ends between them, so exactly the first MAX_RENAMES are listed.
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["renamed_overflow"], true);
    let expected: Vec<Value> = (0..MAX_RENAMES)
        .map(|i| pair(&dir.join(format!("f{i}")), &dir.join(format!("g{i}"))))
        .collect();
    assert_eq!(renamed(&events), expected);
}
