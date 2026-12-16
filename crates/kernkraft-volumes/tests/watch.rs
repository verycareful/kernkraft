// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The mountinfo half of the volume watcher against the real kernel (a mount
//! in a private mount namespace). The UDisks2 half is in `udisks_bus.rs`.
//!
//! A test cannot mount in this process without root. The mount test and
//! the quiet test each start a `Sandbox` (see `common/mod.rs`) and watch its
//! mount table.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::mpsc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use common::Sandbox;
use kernkraft_bus::BusError;
use kernkraft_volumes::{watch, watch_with, OnChange, VolumesError, DEBOUNCE, DROP_WAIT};

mod common;

fn collector() -> (OnChange, mpsc::Receiver<Vec<VolumesError>>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    (
        Box::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }),
        rx,
    )
}

fn absent_bus() -> BusError {
    BusError::Connect {
        target: "/run/dbus/system_bus_socket".into(),
        defaulted: true,
        source: std::io::Error::from(std::io::ErrorKind::NotFound),
    }
}

/// A mount and an unmount each make the polled descriptor ready; nothing
/// else does.
#[test]
fn mount_and_unmount_call_back() {
    let mut sb = Sandbox::start();
    let (cb, rx) = collector();
    let (_watcher, problems) = watch_with(sb.mountinfo(), Err(absent_bus()), cb).unwrap();
    assert_eq!(problems.len(), 1);

    // Quiet until something happens.
    assert!(rx.recv_timeout(DEBOUNCE * 3).is_err());

    sb.step("mounted");
    let errors = rx.recv_timeout(Duration::from_secs(5)).expect("mount");
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        rx.recv_timeout(DEBOUNCE * 3).is_err(),
        "one callback per mount"
    );

    sb.step("unmounted");
    let errors = rx.recv_timeout(Duration::from_secs(5)).expect("unmount");
    assert!(errors.is_empty(), "{errors:?}");
}

/// A descriptor stays quiet while nothing is mounted, and dropping the
/// watcher returns promptly. The descriptor is an idle sandbox's: its mount
/// namespace is private, so nothing outside the test can make it ready,
/// where the test process's own namespace changes whenever the machine
/// mounts something.
#[test]
fn quiet_descriptor_and_prompt_drop() {
    let sb = Sandbox::start();
    let (cb, rx) = collector();
    let (watcher, _) = watch_with(sb.mountinfo(), Err(absent_bus()), cb).unwrap();
    assert!(rx.recv_timeout(DEBOUNCE * 3).is_err());
    let t = Instant::now();
    drop(watcher);
    assert!(t.elapsed() < DROP_WAIT / 2);
    // The callback is gone with the worker: the channel disconnects.
    assert!(matches!(
        rx.recv_timeout(DEBOUNCE),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

/// The standard entry point opens the process's own mountinfo and starts
/// on this machine, whatever it has on its system bus.
#[test]
fn live_watch_starts_and_stops() {
    let (cb, _rx) = collector();
    let (watcher, problems) = watch(cb).unwrap();
    // At most the system bus or UDisks2 being absent. A refused subscription
    // or an I/O failure of the mount half is a defect, not an environment.
    assert!(problems.len() <= 1, "{problems:?}");
    for p in &problems {
        assert!(
            matches!(p, VolumesError::Bus(_) | VolumesError::UdisksAbsent),
            "{p:?}"
        );
    }
    let t = Instant::now();
    drop(watcher);
    assert!(t.elapsed() < DROP_WAIT / 2);
}
