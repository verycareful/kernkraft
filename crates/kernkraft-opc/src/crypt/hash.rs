// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The hashes the encryption descriptors name (MS-OFFCRYPTO section 2.3.4.10),
//! the password's spun hash and the AES the data is encrypted with.

use aes::cipher::{
    Array, BlockCipherDecrypt, BlockModeDecrypt, BlockModeEncrypt, KeyInit, KeyIvInit,
};
use hmac::{Hmac, Mac};
use kernkraft_fs::Progress;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::OpcError;

use super::{damaged, unsupported, Password};

/// The block of AES, whatever its key (FIPS 197).
pub(super) const BLOCK: usize = 16;

/// How many spins pass between two looks at whether to stop.
const SPINS_PER_POLL: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Algorithm {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Algorithm {
    pub fn named(name: &str) -> Result<Self, OpcError> {
        match name {
            "SHA1" | "SHA-1" => Ok(Algorithm::Sha1),
            "SHA256" => Ok(Algorithm::Sha256),
            "SHA384" => Ok(Algorithm::Sha384),
            "SHA512" => Ok(Algorithm::Sha512),
            other => Err(unsupported(format!("the hash {other:?}"))),
        }
    }

    pub fn size(self) -> usize {
        match self {
            Algorithm::Sha1 => 20,
            Algorithm::Sha256 => 32,
            Algorithm::Sha384 => 48,
            Algorithm::Sha512 => 64,
        }
    }

    /// The hash of `parts`, one after the other.
    pub fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        fn of<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut hash = D::new();
            for part in parts {
                hash.update(part);
            }
            hash.finalize().to_vec()
        }
        match self {
            Algorithm::Sha1 => of::<Sha1>(parts),
            Algorithm::Sha256 => of::<Sha256>(parts),
            Algorithm::Sha384 => of::<Sha384>(parts),
            Algorithm::Sha512 => of::<Sha512>(parts),
        }
    }

    /// The password hashed with `salt` and spun `spins` times (sections
    /// 2.3.4.7 and 2.3.4.11).
    pub fn spun(
        self,
        salt: &[u8],
        password: &Password,
        spins: u32,
        progress: &dyn Progress,
    ) -> Result<Vec<u8>, OpcError> {
        let mut hash = self.digest(&[salt, &password.utf16()]);
        for spin in 0..spins {
            if spin % SPINS_PER_POLL == 0 && progress.is_cancelled() {
                return Err(OpcError::Cancelled);
            }
            hash = self.digest(&[&spin.to_le_bytes(), &hash]);
        }
        Ok(hash)
    }

    /// The HMAC (RFC 2104) of `message` under `key`.
    pub fn hmac(self, key: &[u8], message: &[u8]) -> Result<Vec<u8>, OpcError> {
        macro_rules! of {
            ($hash:ty) => {{
                let mut mac = <Hmac<$hash> as KeyInit>::new_from_slice(key)
                    .map_err(|_| damaged("its integrity key has no length"))?;
                mac.update(message);
                mac.finalize().into_bytes().to_vec()
            }};
        }
        Ok(match self {
            Algorithm::Sha1 => of!(Sha1),
            Algorithm::Sha256 => of!(Sha256),
            Algorithm::Sha384 => of!(Sha384),
            Algorithm::Sha512 => of!(Sha512),
        })
    }
}

/// `bytes` made `length` long: cut, or filled with 0x36 (section 2.3.4.11).
pub(super) fn fitted(mut bytes: Vec<u8>, length: usize) -> Vec<u8> {
    bytes.resize(length, 0x36);
    bytes
}

/// An AES key of 128, 192 or 256 bits.
pub(super) enum Key {
    Aes128(aes::Aes128),
    Aes192(aes::Aes192),
    Aes256(aes::Aes256),
}

impl Key {
    pub fn new(bytes: &[u8]) -> Result<Self, OpcError> {
        let refused = |_| unsupported(format!("an AES key of {} bytes", bytes.len()));
        Ok(match bytes.len() {
            16 => Key::Aes128(aes::Aes128::new_from_slice(bytes).map_err(refused)?),
            24 => Key::Aes192(aes::Aes192::new_from_slice(bytes).map_err(refused)?),
            32 => Key::Aes256(aes::Aes256::new_from_slice(bytes).map_err(refused)?),
            n => return Err(unsupported(format!("an AES key of {n} bytes"))),
        })
    }

    /// Decrypts whole blocks of `data` on their own (ECB mode).
    pub fn decrypt_each(&self, data: &mut [u8]) {
        let (blocks, _) = Array::slice_as_chunks_mut(data);
        match self {
            Key::Aes128(k) => k.decrypt_blocks(blocks),
            Key::Aes192(k) => k.decrypt_blocks(blocks),
            Key::Aes256(k) => k.decrypt_blocks(blocks),
        }
    }
}

/// CBC over the whole blocks of `data`, from `iv`, under the key `key`.
macro_rules! chained {
    ($name:ident, $mode:ident, $run:ident) => {
        pub(super) fn $name(key: &[u8], iv: &[u8], data: &mut [u8]) -> Result<(), OpcError> {
            let (blocks, _) = Array::slice_as_chunks_mut(data);
            let refused = |_| damaged("a key or vector has the wrong length");
            match key.len() {
                16 => cbc::$mode::<aes::Aes128>::new_from_slices(key, iv)
                    .map_err(refused)?
                    .$run(blocks),
                24 => cbc::$mode::<aes::Aes192>::new_from_slices(key, iv)
                    .map_err(refused)?
                    .$run(blocks),
                32 => cbc::$mode::<aes::Aes256>::new_from_slices(key, iv)
                    .map_err(refused)?
                    .$run(blocks),
                n => return Err(unsupported(format!("an AES key of {n} bytes"))),
            }
            Ok(())
        }
    };
}

chained!(cbc_decrypt, Decryptor, decrypt_blocks);
chained!(cbc_encrypt, Encryptor, encrypt_blocks);
