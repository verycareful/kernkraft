// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! RC4 CryptoAPI encryption (MS-OFFCRYPTO section 2.3.5), which binary
//! Office documents use: parts of the file are each encrypted with RC4 under
//! a key made from the password and the part's block number. It carries no
//! integrity check. It is only read.

use std::fmt;

use rc4::cipher::{KeyInit, StreamCipher};
use rc4::Rc4;

use crate::OpcError;

use super::hash::Algorithm;
use super::{damaged, unsupported, Password};

/// The minor version of this encryption, and its major versions (section
/// 2.3.5.1).
const MINOR: u16 = 2;
const MAJORS: std::ops::RangeInclusive<u16> = 2..=4;
/// The flags of the header (section 2.3.1).
const F_CRYPTO_API: u32 = 0x04;
const F_EXTERNAL: u32 = 0x10;
/// The algorithm identifiers (section 2.3.2): RC4 and SHA-1.
const RC4: u32 = 0x6801;
const SHA1: u32 = 0x8004;
/// Where the header starts, and where its fields lie in it.
const HEADER_AT: usize = 12;
const ALG_ID: usize = 8;
const ALG_ID_HASH: usize = 12;
const KEY_SIZE: usize = 16;
/// The shortest header: every field up to the provider's name.
const HEADER_MIN: usize = 32;
/// The key sizes in bits (section 2.3.5.1); none written means the least.
const LEAST_BITS: u32 = 40;
const MOST_BITS: u32 = 128;
/// A 40-bit key is the first five bytes of the hash, filled with zeros to
/// 128 bits (section 2.3.5.2).
const FILLED_KEY: usize = 16;
/// The verifier's parts (section 2.3.3).
const SALT: usize = 16;
const VERIFIER: usize = 16;
const SHA1_SIZE: usize = 20;
const VERIFIER_LEN: usize = 4 + SALT + VERIFIER + 4 + SHA1_SIZE;

/// An opened RC4 CryptoAPI encryption. Its `Debug` text hides the key.
pub struct Rc4CryptoApi {
    /// The hash of the salt and password, which every block's key comes from.
    base: Vec<u8>,
    key_bits: u32,
}

impl fmt::Debug for Rc4CryptoApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Rc4CryptoApi(hidden)")
    }
}

fn cut_short() -> OpcError {
    damaged("its encryption information is cut short")
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, OpcError> {
    bytes
        .get(at..)
        .and_then(<[u8]>::first_chunk)
        .map(|b| u16::from_le_bytes(*b))
        .ok_or_else(cut_short)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, OpcError> {
    bytes
        .get(at..)
        .and_then(<[u8]>::first_chunk)
        .map(|b| u32::from_le_bytes(*b))
        .ok_or_else(cut_short)
}

impl Rc4CryptoApi {
    /// Reads the encryption header of section 2.3.5.1 and its verifier, and
    /// checks `password` against it (section 2.3.5.6).
    ///
    /// # Errors
    ///
    /// `WrongPassword`, `UnsupportedEncryption` for another cipher or hash,
    /// and `Malformed` for a description that is not as specified.
    pub fn open(description: &[u8], password: &Password) -> Result<Self, OpcError> {
        let (major, minor) = (u16_at(description, 0)?, u16_at(description, 2)?);
        if minor != MINOR || !MAJORS.contains(&major) {
            return Err(unsupported(format!("encryption version {major}.{minor}")));
        }
        let flags = u32_at(description, 4)?;
        if flags & F_EXTERNAL != 0 || flags & F_CRYPTO_API == 0 {
            return Err(unsupported("encryption other than RC4 CryptoAPI"));
        }
        let size = u32_at(description, 8)? as usize;
        let header = description
            .get(HEADER_AT..)
            .and_then(|rest| rest.get(..size))
            .filter(|h| h.len() >= HEADER_MIN)
            .ok_or_else(cut_short)?;
        let algorithm = u32_at(header, ALG_ID)?;
        if algorithm != RC4 {
            return Err(unsupported(format!("the cipher numbered {algorithm:#x}")));
        }
        let hash = u32_at(header, ALG_ID_HASH)?;
        if hash != SHA1 {
            return Err(unsupported(format!("the hash numbered {hash:#x}")));
        }
        let key_bits = match u32_at(header, KEY_SIZE)? {
            0 => LEAST_BITS,
            bits @ LEAST_BITS..=MOST_BITS if bits % 8 == 0 => bits,
            bits => return Err(unsupported(format!("an RC4 key of {bits} bits"))),
        };
        let held = description
            .get(HEADER_AT + size..)
            .filter(|v| v.len() >= VERIFIER_LEN)
            .ok_or_else(cut_short)?;
        if u32_at(held, 0)? as usize != SALT
            || u32_at(held, 4 + SALT + VERIFIER)? as usize != SHA1_SIZE
        {
            return Err(damaged("the password verifier is not as specified"));
        }
        let sha = Algorithm::Sha1;
        let salt = &held[4..4 + SALT];
        let out = Self {
            base: sha.digest(&[salt, &password.utf16()]),
            key_bits,
        };
        // The verifier and its hash are one run of the first block's key.
        let mut check = held[4 + SALT..VERIFIER_LEN].to_vec();
        check.drain(VERIFIER..VERIFIER + 4);
        out.apply(0, &mut check)?;
        let (verifier, stored) = check.split_at(VERIFIER);
        if sha.digest(&[verifier]) != stored {
            return Err(OpcError::WrongPassword);
        }
        Ok(out)
    }

    /// Decrypts `data` in place with the key of `block`, from the start of
    /// that key's stream (section 2.3.5.2).
    ///
    /// # Errors
    ///
    /// `Malformed` where the key cannot be taken, which no size `open` lets
    /// through gives.
    pub fn apply(&self, block: u32, data: &mut [u8]) -> Result<(), OpcError> {
        let hash = Algorithm::Sha1.digest(&[&self.base, &block.to_le_bytes()]);
        let mut key = hash[..self.key_bits as usize / 8].to_vec();
        if self.key_bits == LEAST_BITS {
            key.resize(FILLED_KEY, 0);
        }
        let mut cipher = Rc4::new_from_slice(&key).map_err(|_| damaged("its key has no length"))?;
        cipher.apply_keystream(data);
        Ok(())
    }
}
