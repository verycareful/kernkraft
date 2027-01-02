// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A damaged macro project is refused or read, never a panic.

#![allow(clippy::unwrap_used)]

#[path = "support/project_file.rs"]
mod project_file;

use kernkraft_opc::Limits;
use kernkraft_vba::Project;
use project_file::file;

const SOURCE: &str = "Attribute VB_Name = \"Module1\"\r\n\
    Sub Ask()\r\n\
    Dim total As Long\r\n\
    For i = 1 To 10: total = total + i: Next\r\n\
    MsgBox \"Total \" & total\r\n\
    End Sub\r\n";

#[test]
fn cut_and_altered_projects_never_panic() {
    let whole = file(&[("Module1", true, SOURCE)]);
    let limits = Limits::default();
    assert!(Project::read(whole.clone(), &limits).is_ok());
    // Each result is free to be an error; only a panic or a hang fails.
    for at in 0..whole.len() {
        let _ = Project::read(whole[..at].to_vec(), &limits);
        for change in [0x01, 0x1f, 0x80, 0xff] {
            let mut altered = whole.clone();
            altered[at] ^= change;
            let _ = Project::read(altered, &limits);
        }
    }
    for (at, window) in whole.windows(4).enumerate() {
        // Lengths, counts and sector numbers put past what the file holds.
        if window[2] == 0 && window[3] == 0 {
            for value in [u32::MAX, i32::MAX as u32, 0x0100_0000] {
                let mut altered = whole.clone();
                altered[at..at + 4].copy_from_slice(&value.to_le_bytes());
                let _ = Project::read(altered, &limits);
            }
        }
    }
}
