// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Name rules for entries kernkraft creates or renames.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::naming::numbered;
use crate::FsError;

/// Checks that `name` is a single path component: non-empty, no `/`, no NUL,
/// and not `.` or `..`.
pub fn validate_name(name: &str) -> Result<(), FsError> {
    let bad = name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']);
    if bad {
        Err(FsError::InvalidName {
            name: name.to_string(),
        })
    } else {
        Ok(())
    }
}

/// `name` if nothing in `dir` has it, else the first free `name (n)`,
/// n = 2, 3, ... The suffix goes before the extension of a file
/// (`a (2).txt`) and at the end of a directory or dotfile name. Whether
/// `name` is a directory is read from the entry already in `dir`.
///
/// A numbered name that would pass `NAME_MAX` (255 bytes) has the part before
/// the number cut to fit, at a character boundary. A lookup that fails for
/// any reason but the name not being there is [`FsError::Io`]: it says
/// neither that the name is taken nor that it is free.
pub fn unique_name(dir: &Path, name: &str) -> Result<String, FsError> {
    let is_dir = fs::symlink_metadata(dir.join(name))
        .map(|m| m.is_dir())
        .unwrap_or(false);
    let free = unique_name_for(dir, OsStr::new(name), is_dir)?;
    // A text name is numbered as text, so nothing is replaced.
    Ok(free.to_string_lossy().into_owned())
}

/// [`unique_name`] for an entry whose kind the caller knows.
///
/// A name counts as taken when anything is there, a dangling symlink
/// included: a name is only offered when it is certain not to replace
/// anything. [`FsError::Exists`] if every number is taken.
pub(crate) fn unique_name_for(dir: &Path, name: &OsStr, is_dir: bool) -> Result<OsString, FsError> {
    let free = |candidate: &OsStr| {
        let path = dir.join(candidate);
        match fs::symlink_metadata(&path) {
            Ok(_) => Ok(false),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
            Err(e) => Err(FsError::io(&path, e)),
        }
    };
    if free(name)? {
        return Ok(name.to_os_string());
    }
    for n in 2..=u32::MAX {
        let candidate = numbered(name, Some(n), !is_dir, 0);
        if free(&candidate)? {
            return Ok(candidate);
        }
    }
    Err(FsError::Exists {
        path: dir.join(name),
    })
}
