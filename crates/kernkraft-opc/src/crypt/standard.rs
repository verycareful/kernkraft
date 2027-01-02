// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Standard encryption (MS-OFFCRYPTO sections 2.3.4.5 to 2.3.4.9), as Office
//! 2007 writes it: AES in ECB mode under a key spun from the password with
//! SHA-1. It carries no integrity check. It is only read.

use kernkraft_fs::Progress;

use crate::OpcError;

use super::hash::{Algorithm, Key, BLOCK};
use super::{damaged, split, unsupported, Opened, Password};

/// The spins of the password's hash (section 2.3.4.7).
const SPINS: u32 = 50_000;
/// The algorithm identifiers (section 2.3.2): AES-128, -192 and -256, and
/// SHA-1.
const AES: [(u32, usize); 3] = [(0x660E, 128), (0x660F, 192), (0x6610, 256)];
const SHA1: u32 = 0x8004;
/// The header's flags (section 2.3.1).
const F_AES: u32 = 0x20;
const F_EXTERNAL: u32 = 0x10;
/// Where the fields of the header lie (section 2.3.2), after its flags.
const ALG_ID: usize = 8;
const ALG_ID_HASH: usize = 12;
const KEY_SIZE: usize = 16;
/// The shortest header: every field up to the provider's name.
const HEADER_MIN: usize = 32;
/// The verifier (section 2.3.3): the salt size, salt, encrypted verifier,
/// hash size and encrypted hash of two blocks.
const SALT: usize = 16;
const VERIFIER_LEN: usize = 4 + SALT + BLOCK + 4 + 2 * BLOCK;
const SHA1_SIZE: usize = 20;

pub(crate) struct Descriptor {
    key_bits: usize,
    salt: [u8; SALT],
    verifier: [u8; BLOCK],
    verifier_hash: [u8; 2 * BLOCK],
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, OpcError> {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| damaged("the encryption description is cut short"))
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], OpcError> {
    bytes
        .get(at..at + N)
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| damaged("the encryption description is cut short"))
}

impl Descriptor {
    /// Reads the `EncryptionInfo` stream: the version, the header's flags
    /// again, its size, the header and the verifier.
    pub fn read(info: &[u8]) -> Result<Self, OpcError> {
        let flags = u32_at(info, 4)?;
        if flags & F_EXTERNAL != 0 {
            return Err(unsupported("extensible encryption by another program"));
        }
        if flags & F_AES == 0 {
            return Err(unsupported("RC4 encryption of a package"));
        }
        let size = u32_at(info, 8)? as usize;
        let header = info
            .get(12..)
            .and_then(|rest| rest.get(..size))
            .filter(|h| h.len() >= HEADER_MIN)
            .ok_or_else(|| damaged("the encryption header is cut short"))?;
        let algorithm = u32_at(header, ALG_ID)?;
        let key_bits = AES
            .iter()
            .find(|a| a.0 == algorithm)
            .map(|a| a.1)
            .ok_or_else(|| unsupported(format!("the cipher numbered {algorithm:#x}")))?;
        let hash = u32_at(header, ALG_ID_HASH)?;
        if hash != SHA1 && hash != 0 {
            return Err(unsupported(format!("the hash numbered {hash:#x}")));
        }
        if u32_at(header, KEY_SIZE)? as usize != key_bits {
            return Err(damaged("the key size is not the cipher's"));
        }
        let held = info
            .get(12 + size..)
            .filter(|v| v.len() >= VERIFIER_LEN)
            .ok_or_else(|| damaged("the password verifier is cut short"))?;
        if u32_at(held, 0)? as usize != SALT
            || u32_at(held, 4 + SALT + BLOCK)? as usize != SHA1_SIZE
        {
            return Err(damaged("the password verifier is not as specified"));
        }
        Ok(Self {
            key_bits,
            salt: array(held, 4)?,
            verifier: array(held, 4 + SALT)?,
            verifier_hash: array(held, 4 + SALT + BLOCK + 4)?,
        })
    }

    /// The key (section 2.3.4.7), checked against the verifier (section
    /// 2.3.4.9).
    fn key(&self, password: &Password, progress: &dyn Progress) -> Result<Key, OpcError> {
        let sha = Algorithm::Sha1;
        let spun = sha.spun(&self.salt, password, SPINS, progress)?;
        let last = sha.digest(&[&spun, &0u32.to_le_bytes()]);
        let derived = |fill: u8| {
            let mut buffer = [fill; 64];
            for (b, h) in buffer.iter_mut().zip(&last) {
                *b ^= h;
            }
            sha.digest(&[&buffer])
        };
        let mut key = derived(0x36);
        key.extend(derived(0x5C));
        key.truncate(self.key_bits / 8);
        let key = Key::new(&key)?;
        let mut verifier = self.verifier;
        key.decrypt_each(&mut verifier);
        let mut held = self.verifier_hash;
        key.decrypt_each(&mut held);
        if sha.digest(&[&verifier])[..] != held[..SHA1_SIZE] {
            return Err(OpcError::WrongPassword);
        }
        Ok(key)
    }

    pub fn decrypt(
        &self,
        stream: &[u8],
        password: &Password,
        progress: &dyn Progress,
    ) -> Result<Opened, OpcError> {
        let key = self.key(password, progress)?;
        let (size, data) = split(stream)?;
        let mut package = data
            .get(..size.next_multiple_of(BLOCK))
            .ok_or(OpcError::Altered)?
            .to_vec();
        key.decrypt_each(&mut package);
        package.truncate(size);
        Ok(Opened {
            package,
            unchecked: false,
        })
    }
}
