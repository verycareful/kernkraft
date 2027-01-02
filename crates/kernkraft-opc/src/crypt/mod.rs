// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Documents protected with a password (MS-OFFCRYPTO section 2.3.4): the
//! whole package is encrypted and kept as a stream of a compound file, beside
//! a description of how. Agile encryption is read and written, the standard
//! encryption of Office 2007 is read.

mod agile;
mod hash;
mod rc4_api;
mod spaces;
mod standard;

use std::fmt;

use kernkraft_fs::Progress;

use crate::cfb::{self, CompoundFile, Item};
use crate::OpcError;

pub use rc4_api::Rc4CryptoApi;

/// The streams of an encrypted document (sections 2.3.4.4 and 2.3.4.5).
const PACKAGE: &str = "EncryptedPackage";
const INFO: &str = "EncryptionInfo";

/// The password of a document. It is never shown: its `Debug` text hides it
/// and no error carries it.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(String);

impl Password {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// As the key derivations take it: UTF-16, little-endian, with no closing
    /// null.
    fn utf16(&self) -> Vec<u8> {
        self.0.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(hidden)")
    }
}

/// What a compound file holds.
pub(crate) enum Kind {
    /// The old binary format, or another compound file that is no package.
    NotEncrypted,
    Encrypted(Box<Descriptor>),
}

/// How a document is encrypted.
pub(crate) enum Descriptor {
    Agile(agile::Descriptor),
    Standard(standard::Descriptor),
}

/// The package taken out of an encrypted document.
pub(crate) struct Opened {
    pub package: Vec<u8>,
    /// The file holds no integrity check, though its form has one.
    pub unchecked: bool,
}

fn unsupported(what: impl Into<String>) -> OpcError {
    OpcError::UnsupportedEncryption { what: what.into() }
}

fn damaged(why: &str) -> OpcError {
    OpcError::Malformed {
        part: "the encryption".to_owned(),
        why: why.to_owned(),
    }
}

/// Whether `file` holds an encrypted package, and how it is encrypted. A form
/// of encryption that cannot be opened is an error here, before a password is
/// asked for.
pub(crate) fn examine(file: &CompoundFile) -> Result<Kind, OpcError> {
    // Section 2.2.4: documents under rights management name their transform
    // so.
    if file.is_storage(&["\u{6}DataSpaces", "TransformInfo", "DRMEncryptedTransform"]) {
        return Err(unsupported("rights management, which needs its server"));
    }
    if !file.is_stream(&[PACKAGE]) {
        return Ok(Kind::NotEncrypted);
    }
    let Some(info) = file.stream(&[INFO])? else {
        return Err(damaged("it has no encryption information"));
    };
    let version = |at: usize| {
        info.get(at..at + 2)
            .and_then(|b| b.try_into().ok())
            .map(u16::from_le_bytes)
            .ok_or_else(|| damaged("its encryption information is cut short"))
    };
    let descriptor = match (version(0)?, version(2)?) {
        // Sections 2.3.4.10, 2.3.4.5 and 2.3.4.6.
        (4, 4) => Descriptor::Agile(agile::Descriptor::read(&info)?),
        (2..=4, 2) => Descriptor::Standard(standard::Descriptor::read(&info)?),
        (3 | 4, 3) => return Err(unsupported("extensible encryption by another program")),
        (major, minor) => return Err(unsupported(format!("encryption version {major}.{minor}"))),
    };
    Ok(Kind::Encrypted(Box::new(descriptor)))
}

/// The package in `file`, decrypted with `password`.
pub(crate) fn decrypt(
    file: &CompoundFile,
    descriptor: &Descriptor,
    password: &Password,
    progress: &dyn Progress,
) -> Result<Opened, OpcError> {
    let stream = file
        .stream(&[PACKAGE])?
        .ok_or_else(|| damaged("it has no encrypted package"))?;
    match descriptor {
        Descriptor::Agile(agile) => agile.decrypt(&stream, password, progress),
        Descriptor::Standard(standard) => standard.decrypt(&stream, password, progress),
    }
}

/// `package` encrypted with `password` as Office writes it: agile encryption
/// with AES-256 and SHA-512, in a compound file.
pub(crate) fn encrypt(package: &[u8], password: &Password) -> Result<Vec<u8>, OpcError> {
    if password.is_empty() {
        return Err(OpcError::InvalidEdit {
            why: "a password cannot be empty",
        });
    }
    let (info, stream) = agile::encrypt(package, password)?;
    cfb::write(&[
        Item::Stream {
            name: INFO.to_owned(),
            data: info,
        },
        Item::Stream {
            name: PACKAGE.to_owned(),
            data: stream,
        },
        spaces::storage(),
    ])
}

/// The package stream's own size field and the encrypted data after it
/// (section 2.3.4.4).
fn split(stream: &[u8]) -> Result<(usize, &[u8]), OpcError> {
    let (size, data) = stream
        .split_first_chunk::<8>()
        .ok_or_else(|| damaged("the encrypted package is cut short"))?;
    let size = usize::try_from(u64::from_le_bytes(*size))
        .ok()
        .filter(|&s| s <= data.len())
        .ok_or(OpcError::Altered)?;
    Ok((size, data))
}
