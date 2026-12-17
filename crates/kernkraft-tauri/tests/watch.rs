// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Folder watching: `dir-changed` once per burst, with the renames inside
//! the folder and the names of the other entries that changed; `dir-gone`
//! when the folder itself goes away.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use common::{env, w, Env};
use kernkraft_tauri::{DEBOUNCE_MS, EVENT_DIR_CHANGED, EVENT_DIR_GONE, MAX_CHANGED, MAX_RENAMES};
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
    let written: BTreeSet<String> = (0..50).map(|i| json(&dir.join(format!("f{i}")))).collect();
    assert_eq!(event.payload["key"], "tab-1");
    assert_eq!(changed(std::slice::from_ref(&event.payload)), written);
    assert!(event.payload.get("relist").is_none());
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
    assert!(events.iter().all(|p| p.get("renamed").is_none()));
    assert_eq!(
        changed(&events),
        BTreeSet::from([json(&dir.join("in")), json(&dir.join("out"))])
    );
}

/// Every name in the `changed` lists of `events`, each as its JSON text
/// (a JSON value has no order, its text does).
fn changed(events: &[Value]) -> BTreeSet<String> {
    events
        .iter()
        .filter_map(|p| p.get("changed"))
        .flat_map(|c| {
            c.as_array()
                .unwrap()
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// `path` as the JSON text the event carries for it.
fn json(path: &std::path::Path) -> String {
    serde_json::to_value(w(path)).unwrap().to_string()
}

#[test]
fn a_file_written_through_a_burst_is_named_and_nothing_else() {
    let e = env();
    let dir = e.dir("watched");
    for i in 0..200 {
        fs::write(dir.join(format!("still{i}")), "x").unwrap();
    }
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    let mut file = fs::File::create(dir.join("download.part")).unwrap();
    for _ in 0..20 {
        std::io::Write::write_all(&mut file, &[0u8; 4096]).unwrap();
        std::thread::sleep(Duration::from_millis(DEBOUNCE_MS / 4));
    }
    drop(file);

    let events = changes_until_quiet(&e);
    assert!(!events.is_empty());
    for payload in &events {
        assert_eq!(
            payload,
            &serde_json::json!({"key": "k", "changed": [w(&dir.join("download.part"))]})
        );
    }
}

#[test]
fn a_change_of_the_folder_itself_asks_for_a_new_listing() {
    use std::os::unix::fs::PermissionsExt;
    let e = env();
    let dir = e.dir("watched");
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).unwrap();

    let events = changes_until_quiet(&e);
    assert_eq!(events, [serde_json::json!({"key": "k", "relist": true})]);
}

#[test]
fn names_past_the_cap_ask_for_a_new_listing() {
    let e = env();
    let dir = e.dir("watched");
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    for i in 0..=MAX_CHANGED {
        fs::write(dir.join(format!("f{i}")), "").unwrap();
    }

    let events = changes_until_quiet(&e);
    assert!(events.iter().any(|p| p["relist"] == true));
    let named = events
        .iter()
        .filter_map(|p| p.get("changed"))
        .map(|c| c.as_array().unwrap().len());
    assert!(named.into_iter().all(|n| n <= MAX_CHANGED));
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

/// The keys `events` are for, sorted.
fn keys(events: &[Value]) -> Vec<&str> {
    let mut keys: Vec<&str> = events.iter().map(|p| p["key"].as_str().unwrap()).collect();
    keys.sort_unstable();
    keys
}

#[test]
fn more_folders_than_the_inotify_instance_limit_are_watched() {
    // inotify(7): the most inotify instances one user may have.
    let limit: usize = fs::read_to_string("/proc/sys/fs/inotify/max_user_instances")
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let e = env();
    let dirs: Vec<_> = (0..=limit).map(|i| e.dir(&format!("d{i}"))).collect();
    for (i, dir) in dirs.iter().enumerate() {
        e.kk.watch_dir(i.to_string(), w(dir), None).unwrap();
    }
    for dir in &dirs {
        fs::write(dir.join("new"), "").unwrap();
    }
    let mut waiting: BTreeSet<String> = (0..dirs.len()).map(|i| i.to_string()).collect();
    while !waiting.is_empty() {
        let event = e.next_event();
        assert_eq!(event.name, EVENT_DIR_CHANGED);
        waiting.remove(event.payload["key"].as_str().unwrap());
    }
}

#[test]
fn two_keys_on_one_folder_each_get_its_changes() {
    let e = env();
    let dir = e.dir("watched");
    e.kk.watch_dir("a".into(), w(&dir), None).unwrap();
    e.kk.watch_dir("b".into(), w(&dir), None).unwrap();
    fs::write(dir.join("one"), "").unwrap();
    assert_eq!(keys(&changes_until_quiet(&e)), ["a", "b"]);

    e.kk.unwatch_dir("a").unwrap();
    fs::write(dir.join("two"), "").unwrap();
    assert_eq!(keys(&changes_until_quiet(&e)), ["b"]);
}

#[test]
fn watching_a_folder_again_under_its_key_keeps_one_watch() {
    let e = env();
    let dir = e.dir("watched");
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    e.kk.watch_dir("k".into(), w(&dir), None).unwrap();
    fs::write(dir.join("one"), "").unwrap();
    assert_eq!(keys(&changes_until_quiet(&e)), ["k"]);
}

#[test]
fn deleting_a_folder_two_keys_watch_is_reported_to_both() {
    let e = env();
    let dir = e.dir("watched");
    let other = e.dir("other");
    for key in ["a", "b"] {
        e.kk.watch_dir(key.into(), w(&dir), None).unwrap();
    }
    e.kk.watch_dir("c".into(), w(&other), None).unwrap();
    fs::remove_dir(&dir).unwrap();
    let mut gone = BTreeSet::new();
    while gone.len() < 2 {
        let event = e.next_event();
        assert_eq!(event.name, EVENT_DIR_GONE);
        gone.insert(event.payload["key"].as_str().unwrap().to_owned());
    }
    assert_eq!(gone, BTreeSet::from(["a".to_owned(), "b".to_owned()]));

    // The other folder is still watched.
    fs::write(other.join("new"), "").unwrap();
    assert_eq!(keys(&changes_until_quiet(&e)), ["c"]);
}

#[test]
fn a_moved_folder_watched_at_its_new_path_is_not_reported_gone() {
    // The move is queued on the folder's inode, which the second key
    // watches too: it was before that key, so it is only the first key's.
    let e = env();
    let old = e.dir("old");
    let new = e.base.join("new");
    e.kk.watch_dir("a".into(), w(&old), None).unwrap();
    fs::rename(&old, &new).unwrap();
    e.kk.watch_dir("b".into(), w(&new), None).unwrap();
    let event = e.next_event();
    assert_eq!(event.name, EVENT_DIR_GONE);
    assert_eq!(event.payload, serde_json::json!({"key": "a"}));

    fs::write(new.join("file"), "").unwrap();
    assert_eq!(keys(&changes_until_quiet(&e)), ["b"]);
}

#[test]
fn a_rename_before_a_key_joined_the_folder_is_not_its_change() {
    let e = env();
    let dir = e.dir("watched");
    fs::write(dir.join("a"), "").unwrap();
    e.kk.watch_dir("first".into(), w(&dir), None).unwrap();
    fs::rename(dir.join("a"), dir.join("b")).unwrap();
    e.kk.watch_dir("second".into(), w(&dir), None).unwrap();
    assert_eq!(keys(&changes_until_quiet(&e)), ["first"]);
}

#[test]
fn each_key_gets_renames_under_the_path_it_watches() {
    let e = env();
    let dir = e.dir("watched");
    let link = e.base.join("link");
    symlink(&dir, &link).unwrap();
    fs::write(dir.join("a"), "").unwrap();
    e.kk.watch_dir("dir".into(), w(&dir), None).unwrap();
    e.kk.watch_dir("link".into(), w(&link), None).unwrap();
    fs::rename(dir.join("a"), dir.join("b")).unwrap();

    let events = changes_until_quiet(&e);
    assert_eq!(keys(&events), ["dir", "link"]);
    for event in events {
        let base = if event["key"] == "dir" { &dir } else { &link };
        assert_eq!(
            event["renamed"],
            serde_json::json!([pair(&base.join("a"), &base.join("b"))])
        );
    }
}
