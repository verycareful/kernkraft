// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Launching: a stub script stands in for the application and records where
//! it ran and what it was given, and how it ends decides what is reported.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kernkraft_xdg_apps::{
    launch, launch_in_terminal, open_terminal, AppsError, DesktopEntry, LaunchFailure,
    LaunchReport, Targets, TerminalPrefs, LAUNCH_FAILURE_WINDOW, LAUNCH_STDERR_KEPT,
};

/// Longest a test waits for something the launched program does at once.
const PROMPT: Duration = Duration::from_secs(5);

/// A report that sends each failure to the receiver.
fn reporter() -> (LaunchReport, Receiver<LaunchFailure>) {
    let (tx, rx) = mpsc::channel();
    let report: LaunchReport = Arc::new(move |f| {
        let _ = tx.send(f);
    });
    (report, rx)
}

fn entry(exec: String) -> DesktopEntry {
    DesktopEntry {
        id: "stub.desktop".to_string(),
        name: "Stub".to_string(),
        exec,
        icon: None,
        mime_types: Vec::new(),
        terminal: false,
        no_display: false,
        try_exec: None,
        hidden: false,
        path: None,
        source: PathBuf::from("/stub.desktop"),
    }
}

#[test]
fn launch_runs_detached_in_cwd_with_files() {
    let work = tempfile::tempdir().unwrap();
    let script = work.path().join("stub.sh");
    fs::write(
        &script,
        "#!/bin/sh\npwd > out.txt\nprintf '%s\\n' \"$@\" >> out.txt\n",
    )
    .unwrap();
    let e = entry(format!("/bin/sh {} %F", script.display()));
    let file = work.path().join("f.txt");
    let (report, failures) = reporter();
    launch(
        &e,
        Targets::Files(std::slice::from_ref(&file)),
        Some(work.path()),
        &report,
    )
    .unwrap();

    let out = work.path().join("out.txt");
    let deadline = Instant::now() + Duration::from_secs(5);
    let text = loop {
        if let Ok(t) = fs::read_to_string(&out) {
            if t.lines().count() >= 2 {
                break t;
            }
        }
        assert!(Instant::now() < deadline, "the stub never ran");
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut lines = text.lines();
    assert_eq!(
        fs::canonicalize(lines.next().unwrap()).unwrap(),
        fs::canonicalize(work.path()).unwrap()
    );
    assert_eq!(lines.next().unwrap(), file.to_str().unwrap());
    // It exited 0: nothing to report.
    assert!(failures.recv_timeout(Duration::from_secs(1)).is_err());
}

#[test]
fn spawn_failure_is_launch_error() {
    let e = entry("/definitely/not/a/program".to_string());
    let (report, failures) = reporter();
    let err = launch(&e, Targets::Files(&[]), None, &report).unwrap_err();
    assert!(matches!(err, AppsError::Launch { ref id, .. } if id == "stub.desktop"));
    // Not started, so the error is the whole account.
    assert!(failures.recv_timeout(Duration::from_secs(1)).is_err());
}

/// Writes `body` as an executable shell script `name` in `dir`.
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Launches `body` as the stub application, with `work` as its directory.
fn run(work: &Path, body: &str) -> Receiver<LaunchFailure> {
    let stub = script(work, "stub.sh", body);
    let (report, failures) = reporter();
    launch(
        &entry(stub.display().to_string()),
        Targets::Files(&[]),
        Some(work),
        &report,
    )
    .unwrap();
    failures
}

/// Waits until `path` exists, which the stub writes as it goes.
fn wait_for(path: &Path, within: Duration) {
    let deadline = Instant::now() + within;
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_program_that_fails_at_once_is_reported_with_its_stderr() {
    let work = tempfile::tempdir().unwrap();
    let failures = run(work.path(), "echo boom >&2; exit 3");
    let f = failures.recv_timeout(PROMPT).unwrap();
    assert_eq!(f.id, "stub.desktop");
    assert_eq!(f.status.code(), Some(3));
    assert_eq!(f.stderr, "boom\n");
}

#[test]
fn a_clean_exit_is_not_reported() {
    let work = tempfile::tempdir().unwrap();
    let failures = run(work.path(), "echo chatter >&2; : > done; exit 0");
    wait_for(&work.path().join("done"), PROMPT);
    assert!(failures.recv_timeout(Duration::from_secs(1)).is_err());
}

#[test]
fn a_failure_after_the_window_is_not_reported() {
    let work = tempfile::tempdir().unwrap();
    let past = LAUNCH_FAILURE_WINDOW.as_secs() + 1;
    let failures = run(
        work.path(),
        &format!("echo late >&2; sleep {past}; : > done; exit 1"),
    );
    wait_for(&work.path().join("done"), LAUNCH_FAILURE_WINDOW + PROMPT);
    assert!(failures.recv_timeout(Duration::from_secs(1)).is_err());
}

#[test]
fn a_flood_of_stderr_neither_blocks_nor_kills_and_the_report_keeps_its_start() {
    let work = tempfile::tempdir().unwrap();
    // 1 MiB, far past a pipe's capacity (pipe(7): 65536 bytes by default):
    // the stub gets to `written` only if its standard error never fills up.
    let failures = run(
        work.path(),
        "head -c 1048576 /dev/zero | tr '\\0' x >&2; : > written; sleep 1; exit 5",
    );
    wait_for(&work.path().join("written"), PROMPT);
    let f = failures.recv_timeout(PROMPT).unwrap();
    // Its own exit, not SIGPIPE.
    assert_eq!(f.status.code(), Some(5));
    assert_eq!(f.stderr, "x".repeat(LAUNCH_STDERR_KEPT));
}

/// A shell wrapper or script may write to its standard error by opening
/// `/dev/stderr` again, with `>` (truncate) or `>>` (append). That opens the
/// file anew, at its own offset, and must work as it does on a pipe.
#[test]
fn a_program_can_open_its_stderr_again_by_path() {
    let work = tempfile::tempdir().unwrap();
    let failures = run(
        work.path(),
        "echo first > /dev/stderr; echo second >> /dev/stderr; exit 4",
    );
    let f = failures.recv_timeout(PROMPT).unwrap();
    assert_eq!(f.status.code(), Some(4));
    assert_eq!(f.stderr, "first\nsecond\n");
}

#[test]
fn a_program_killed_by_a_signal_at_once_reports_the_signal() {
    let work = tempfile::tempdir().unwrap();
    let failures = run(work.path(), "echo dying >&2; kill -TERM $$");
    let f = failures.recv_timeout(PROMPT).unwrap();
    assert_eq!(f.status.code(), None);
    assert_eq!(
        f.status.signal(),
        Some(rustix::process::Signal::TERM.as_raw())
    );
    assert_eq!(f.stderr, "dying\n");
}

#[test]
fn a_child_left_holding_stderr_does_not_delay_the_report() {
    let work = tempfile::tempdir().unwrap();
    // The background child keeps standard error open well past the window;
    // the report must come when the stub exits, not when the last holder
    // closes it.
    let hold = LAUNCH_FAILURE_WINDOW.as_secs() * 2;
    let failures = run(
        work.path(),
        &format!("sleep {hold} & echo handed >&2; exit 4"),
    );
    let f = failures.recv_timeout(LAUNCH_FAILURE_WINDOW).unwrap();
    assert_eq!(f.status.code(), Some(4));
    assert_eq!(f.stderr, "handed\n");
}

#[test]
fn a_terminal_entry_reports_for_the_terminal_emulator() {
    let work = tempfile::tempdir().unwrap();
    let terminal = script(work.path(), "term.sh", "echo no display >&2; exit 2");
    let mut e = entry("/bin/true".to_string());
    e.terminal = true;
    let (report, failures) = reporter();
    let setting = terminal.to_str().unwrap();
    launch_in_terminal(
        &e,
        Targets::Files(&[]),
        Some(work.path()),
        &TerminalPrefs {
            setting: Some(setting),
            base: None,
        },
        &report,
    )
    .unwrap();
    let f = failures.recv_timeout(PROMPT).unwrap();
    assert_eq!(f.id, "stub.desktop");
    assert_eq!(f.status.code(), Some(2));
    assert_eq!(f.stderr, "no display\n");
}

#[test]
fn a_terminal_opened_on_its_own_reports_as_terminal() {
    let work = tempfile::tempdir().unwrap();
    let terminal = script(work.path(), "term.sh", "echo no display >&2; exit 2");
    let (report, failures) = reporter();
    let setting = terminal.to_str().unwrap();
    open_terminal(
        &TerminalPrefs {
            setting: Some(setting),
            base: None,
        },
        work.path(),
        &report,
    )
    .unwrap();
    let f = failures.recv_timeout(PROMPT).unwrap();
    assert_eq!(f.id, "terminal");
    assert_eq!(f.status.code(), Some(2));
    assert_eq!(f.stderr, "no display\n");
}

/// Set to a stub's path, this makes [`launcher_role`] a launcher that starts
/// the stub and exits at once.
const LAUNCHER_STUB: &str = "KERNKRAFT_TEST_LAUNCHER_STUB";

/// The launching process of
/// [`a_program_outlives_a_launcher_that_has_exited`], run as a process of
/// its own from this test binary. Without [`LAUNCHER_STUB`] it does nothing.
#[test]
fn launcher_role() {
    let Some(stub) = std::env::var_os(LAUNCHER_STUB) else {
        return;
    };
    let (report, _failures) = reporter();
    launch(
        &entry(Path::new(&stub).display().to_string()),
        Targets::Files(&[]),
        None,
        &report,
    )
    .unwrap();
    // Ends the process with the reap thread still waiting on the stub.
    std::process::exit(0);
}

/// Issue #78: the program writes to standard error after the process that
/// launched it has exited, and must not be killed for it (`SIGPIPE` gives
/// the exit status 141).
#[test]
fn a_program_outlives_a_launcher_that_has_exited() {
    let work = tempfile::tempdir().unwrap();
    let status = work.path().join("status");
    let stub = script(
        work.path(),
        "stub.sh",
        &format!(
            "sh -c 'sleep 1; echo warning >&2; echo survived'\necho \"exit status $?\" > {}",
            status.display()
        ),
    );
    let launcher = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "launcher_role", "--test-threads=1"])
        .env(LAUNCHER_STUB, &stub)
        .output()
        .unwrap();
    assert!(launcher.status.success(), "{launcher:?}");
    assert!(
        !status.exists(),
        "the stub wrote before the launcher had exited"
    );
    wait_for(&status, PROMPT);
    // The stub writes the line in one go; wait for it to be whole.
    let deadline = Instant::now() + PROMPT;
    let text = loop {
        let text = fs::read_to_string(&status).unwrap();
        if text.ends_with('\n') || Instant::now() >= deadline {
            break text;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(text, "exit status 0\n");
}
