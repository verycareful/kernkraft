// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Running a test again inside a mount namespace of its own.
//!
//! A test that needs a mount cannot make it in this process: unshare(2) with
//! `CLONE_NEWUSER` refuses a process with more than one thread, and the test
//! harness has several. So the test starts this same test binary under
//! `unshare(1)`, where a shell makes the mounts and then runs the test again
//! as the child. Environment variables given by the caller tell the child
//! where things are, and that it is the child. The mounts go away with the
//! namespace.
//!
//! Where unprivileged user namespaces are not allowed (the CI runner's
//! AppArmor policy), `KERN_TEST_SUDO_MOUNTNS=1` makes the namespace with
//! `sudo -n unshare --mount --propagation private`. A refused `unshare` or
//! mount fails the test; nothing is skipped.

// Each test binary uses its own part of this.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

/// Set (to `1`) on CI to make the mount namespace with `sudo`.
const SUDO_ENV: &str = "KERN_TEST_SUDO_MOUNTNS";

/// How the namespace is made, and so who the child is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Enter {
    /// A user namespace in which the invoking user is root. The child keeps
    /// the namespace's privileges.
    UserNamespace,
    /// `sudo`. The child is the invoking user again, with no privileges.
    Sudo,
    /// This process is root already. The child is the user who owns the test
    /// binary, with no privileges.
    Root,
}

impl Enter {
    /// For a test that any user runs.
    pub fn unprivileged() -> Enter {
        if std::env::var(SUDO_ENV).as_deref() == Ok("1") {
            Enter::Sudo
        } else {
            Enter::UserNamespace
        }
    }

    /// The user and group the child runs as, as numbers inside the
    /// namespace.
    pub fn child_ids(self) -> (u32, u32) {
        match self {
            Enter::UserNamespace => (0, 0),
            Enter::Sudo | Enter::Root => {
                let exe = std::fs::metadata(std::env::current_exe().unwrap()).unwrap();
                (exe.uid(), exe.gid())
            }
        }
    }
}

/// Runs `test` (its full name) of this binary again in a new mount
/// namespace, after `script`, a piece of `sh` that gets `args` as `$1`, `$2`
/// and so on and ends at the first command that fails. `vars` are set for the
/// child. Panics with the child's output unless the test ran and passed.
pub fn run_in_namespace(
    enter: Enter,
    test: &str,
    script: &str,
    args: &[&OsStr],
    vars: &[(&str, &Path)],
) {
    let mut cmd = match enter {
        Enter::UserNamespace => {
            let mut c = Command::new("unshare");
            c.args(["--user", "--map-root-user", "--mount"]);
            c
        }
        Enter::Sudo => {
            let mut c = Command::new("sudo");
            c.args(["-n", "unshare", "--mount", "--propagation", "private"]);
            c
        }
        Enter::Root => {
            let mut c = Command::new("unshare");
            c.args(["--mount", "--propagation", "private"]);
            c
        }
    };
    // The shell becomes the command that follows the script's arguments.
    let script = format!("set -e\n{script}\nshift {}\nexec \"$@\"", args.len());
    cmd.args(["sh", "-c", &script, "sh"]).args(args);
    if enter != Enter::UserNamespace {
        let (uid, gid) = enter.child_ids();
        // An empty bounding set leaves the child no capability even when the
        // user it becomes is uid 0 (capabilities(7)).
        cmd.args([
            "setpriv",
            &format!("--reuid={uid}"),
            &format!("--regid={gid}"),
            "--clear-groups",
            "--inh-caps=-all",
            "--bounding-set=-all",
        ]);
    }
    cmd.arg("env");
    for (var, value) in vars {
        let mut assignment = OsString::from(format!("{var}="));
        assignment.push(value);
        cmd.arg(assignment);
    }
    cmd.arg(std::env::current_exe().unwrap()).args([
        "--exact",
        test,
        "--include-ignored",
        "--nocapture",
    ]);

    let out = cmd
        .output()
        .expect("unshare(1) from util-linux (and sudo with KERN_TEST_SUDO_MOUNTNS=1) is needed");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{test} in the mount namespace failed ({})\nstdout:\n{stdout}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    // The child ran the test body, not nothing: `--exact` with a name that
    // matches no test would also succeed.
    assert!(stdout.contains("1 passed"), "{stdout}");
}
