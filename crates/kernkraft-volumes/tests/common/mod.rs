// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A mount table no one else can change: a child in new user and mount
//! namespaces, made with `unshare(1)`, whose `/proc/<pid>/mountinfo` is the
//! same kind of descriptor `watch` polls for the process itself. The kernel
//! makes it ready exactly as it does for a real mount, and only when the
//! child mounts or unmounts: what the machine mounts meanwhile stays out of
//! it.
//!
//! Where unprivileged user namespaces are not allowed (the CI runner's
//! AppArmor policy), the environment variable `KERN_TEST_SUDO_MOUNTNS=1`
//! makes the child run under `sudo -n unshare --mount --propagation private`
//! instead. Only the shell that mounts and unmounts the tmpfs is root; the
//! test and the watcher stay the invoking user, and the root shell's
//! `/proc/<pid>/mountinfo` is world-readable. A refused `unshare` or `sudo`
//! fails the test; nothing falls back to the other form.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// Set (to `1`) on CI to make the mount namespace with `sudo`.
const SUDO_ENV: &str = "KERN_TEST_SUDO_MOUNTNS";

/// A child in new user and mount namespaces that mounts and unmounts a
/// tmpfs when told to, announcing each step on its stdout.
pub struct Sandbox {
    child: Child,
    /// The shell that mounts: the child itself, or under `sudo` the root
    /// shell it started.
    shell_pid: u32,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    _dir: tempfile::TempDir,
}

impl Sandbox {
    pub fn start() -> Sandbox {
        let dir = tempfile::tempdir().unwrap();
        // Every read ends the script on end of input, so a dropped sandbox
        // ends the shell (and with it the namespace and its mounts).
        let script = r#"echo "ready $$"; read go || exit 0; mount -t tmpfs tmpfs "$1" || exit 3; echo mounted; read go || exit 0; umount "$1" || exit 4; echo unmounted; read go || exit 0"#;
        let sudo = std::env::var(SUDO_ENV).as_deref() == Ok("1");
        let mut cmd = if sudo {
            let mut c = Command::new("sudo");
            c.args(["-n", "unshare", "--mount", "--propagation", "private"]);
            c
        } else {
            let mut c = Command::new("unshare");
            c.args(["--user", "--map-root-user", "--mount"]);
            c
        };
        let mut child = cmd
            .args(["sh", "-c", script, "sh"])
            .arg(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("unshare(1) from util-linux (and sudo with KERN_TEST_SUDO_MOUNTNS=1) is needed for this test");
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let shell_pid = line
            .trim()
            .strip_prefix("ready ")
            .and_then(|p| p.parse().ok())
            .unwrap_or_else(|| {
                panic!(
                    "the child did not start (got {line:?}); it needs unprivileged user \
                     namespaces, or sudo -n with {SUDO_ENV}=1"
                )
            });
        Sandbox {
            child,
            shell_pid,
            stdin,
            stdout,
            _dir: dir,
        }
    }

    pub fn mountinfo(&self) -> OwnedFd {
        OwnedFd::from(File::open(format!("/proc/{}/mountinfo", self.shell_pid)).unwrap())
    }

    /// Lets the child do its next step and waits for its announcement.
    #[allow(dead_code)] // Only `watch.rs` mounts.
    pub fn step(&mut self, expect: &str) {
        self.stdin.write_all(b"go\n").unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), expect);
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
