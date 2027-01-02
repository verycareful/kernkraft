// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

use std::path::PathBuf;

/// Every failure `kernkraft-opc` reports.
#[derive(Debug, thiserror::Error)]
pub enum OpcError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("not an Office Open XML package")]
    NotAPackage,
    #[error("a compound file in the old binary Office format")]
    OldOfficeFormat,
    #[error("the package is encrypted with a password")]
    Encrypted,
    #[error("the password is wrong")]
    WrongPassword,
    /// The password is right and the data is not what was encrypted.
    #[error("the encrypted file was changed or damaged: it fails its integrity check")]
    Altered,
    #[error("encrypted in a way Kern cannot open: {what}")]
    UnsupportedEncryption { what: String },
    /// Nothing was written.
    #[error("no random bytes to encrypt with: {0}")]
    NoRandom(getrandom::Error),
    #[error("too large: {what}")]
    TooLarge { what: &'static str },
    #[error("{part}: {why}")]
    Malformed { part: String, why: String },
    /// An edit that would leave the XML or the package broken.
    #[error("cannot edit: {why}")]
    InvalidEdit { why: &'static str },
    /// What was to be saved did not read back as it should; the file is as it
    /// was.
    #[error("not saved: {why}")]
    NotVerified { why: String },
    /// The file could not be replaced.
    #[error(transparent)]
    Save(#[from] kernkraft_fs::FsError),
    #[error("cancelled")]
    Cancelled,
}
