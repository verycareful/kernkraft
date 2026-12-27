// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Agile encryption (MS-OFFCRYPTO sections 2.3.4.10 to 2.3.4.15). The data is
//! encrypted with a random intermediate key, which the description keeps
//! encrypted with a key spun from the password, beside a verifier that tells a
//! wrong password and an HMAC that tells changed data.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use kernkraft_fs::{NoProgress, Progress};
use roxmltree::Node;

use crate::OpcError;

use super::hash::{self, Algorithm, BLOCK};
use super::{damaged, split, unsupported, Opened, Password};

const NAMESPACE: &str = "http://schemas.microsoft.com/office/2006/encryption";
const PASSWORD_URI: &str = "http://schemas.microsoft.com/office/2006/keyEncryptor/password";

/// The data is encrypted in segments of this many bytes (section 2.3.4.15).
const SEGMENT: usize = 4096;
/// The most spins the schema allows (section 2.3.4.10).
const MAX_SPINS: u32 = 10_000_000;
/// The longest salt the schema allows.
const MAX_SALT: usize = 65_536;

/// The block keys (sections 2.3.4.13 and 2.3.4.14).
const VERIFIER_INPUT: [u8; 8] = [0xfe, 0xa7, 0xd2, 0x76, 0x3b, 0x4b, 0x9e, 0x79];
const VERIFIER_VALUE: [u8; 8] = [0xd7, 0xaa, 0x0f, 0x6d, 0x30, 0x61, 0x34, 0x4e];
const KEY_VALUE: [u8; 8] = [0x14, 0x6e, 0x0b, 0xe7, 0xab, 0xac, 0xd0, 0xd6];
const HMAC_KEY: [u8; 8] = [0x5f, 0xb2, 0xad, 0x01, 0x0c, 0xb9, 0xe1, 0xf6];
const HMAC_VALUE: [u8; 8] = [0xa0, 0x67, 0x7f, 0x02, 0xb2, 0x2c, 0x84, 0x33];

/// What is written, as PowerPoint writes it: AES-256 in CBC mode, SHA-512,
/// salts of 16 bytes and 100000 spins.
const SALT: usize = 16;
const KEY_BITS: usize = 256;
const SPINS: u32 = 100_000;
const HASH: Algorithm = Algorithm::Sha512;
const HASH_NAME: &str = "SHA512";
/// The version, then the reserved value (section 2.3.4.10).
const INFO_HEADER: [u8; 8] = [4, 0, 4, 0, 0x40, 0, 0, 0];

/// What `keyData` and `encryptedKey` both say (section 2.3.4.10).
#[derive(Debug, Clone)]
struct Cipher {
    salt: Vec<u8>,
    key: usize,
    hash: Algorithm,
}

pub(crate) struct Descriptor {
    data: Cipher,
    password: Cipher,
    spins: u32,
    verifier_input: Vec<u8>,
    verifier_value: Vec<u8>,
    key_value: Vec<u8>,
    /// The encrypted HMAC key and value, where there is a check.
    integrity: Option<(Vec<u8>, Vec<u8>)>,
}

fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Result<&'a str, OpcError> {
    node.attribute(name)
        .ok_or_else(|| damaged(&format!("the encryption description lacks {name}")))
}

fn number(node: Node<'_, '_>, name: &str) -> Result<u32, OpcError> {
    attribute(node, name)?
        .parse()
        .map_err(|_| damaged(&format!("{name} is not a number")))
}

fn bytes(node: Node<'_, '_>, name: &str) -> Result<Vec<u8>, OpcError> {
    let held = BASE64
        .decode(attribute(node, name)?.trim())
        .map_err(|_| damaged(&format!("{name} is not base64")))?;
    if held.is_empty() || held.len() > MAX_SALT {
        return Err(damaged(&format!("{name} has no usable length")));
    }
    Ok(held)
}

/// A value encrypted with CBC is whole blocks.
fn blocks(node: Node<'_, '_>, name: &str) -> Result<Vec<u8>, OpcError> {
    let held = bytes(node, name)?;
    if held.len() % BLOCK != 0 {
        return Err(damaged(&format!("{name} is not whole blocks")));
    }
    Ok(held)
}

fn cipher(node: Node<'_, '_>) -> Result<Cipher, OpcError> {
    let named = attribute(node, "cipherAlgorithm")?;
    if named != "AES" {
        return Err(unsupported(format!("the cipher {named:?}")));
    }
    let chaining = attribute(node, "cipherChaining")?;
    if chaining != "ChainingModeCBC" {
        return Err(unsupported(format!("the chaining {chaining:?}")));
    }
    if number(node, "blockSize")? as usize != BLOCK {
        return Err(damaged("AES has blocks of 16 bytes"));
    }
    let bits = number(node, "keyBits")?;
    if !matches!(bits, 128 | 192 | 256) {
        return Err(unsupported(format!("an AES key of {bits} bits")));
    }
    let hash = Algorithm::named(attribute(node, "hashAlgorithm")?)?;
    if number(node, "hashSize")? as usize != hash.size() {
        return Err(damaged("the hash size is not the hash's"));
    }
    let salt = bytes(node, "saltValue")?;
    if number(node, "saltSize")? as usize != salt.len() {
        return Err(damaged("the salt is not as long as it says"));
    }
    Ok(Cipher {
        salt,
        key: bits as usize / 8,
        hash,
    })
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

impl Descriptor {
    /// Reads the `EncryptionInfo` stream of an agile document.
    pub fn read(info: &[u8]) -> Result<Self, OpcError> {
        let xml = info
            .get(INFO_HEADER.len()..)
            .and_then(|x| std::str::from_utf8(x).ok())
            .ok_or_else(|| damaged("the encryption description is not text"))?;
        let document = roxmltree::Document::parse(xml)
            .map_err(|_| damaged("the encryption description is not XML"))?;
        let root = document.root_element();
        if !root.has_tag_name((NAMESPACE, "encryption")) {
            return Err(damaged("the encryption description is something else"));
        }
        let lacks = |name: &str| damaged(&format!("the encryption description lacks {name}"));
        let data = cipher(child(root, "keyData").ok_or_else(|| lacks("keyData"))?)?;
        let encryptor = child(root, "keyEncryptors")
            .ok_or_else(|| lacks("keyEncryptors"))?
            .children()
            .filter(|c| c.is_element() && c.attribute("uri") == Some(PASSWORD_URI))
            .find_map(|c| child(c, "encryptedKey"))
            .ok_or_else(|| unsupported("encryption for a certificate only, with no password"))?;
        let password = cipher(encryptor)?;
        let spins = number(encryptor, "spinCount")?;
        if spins > MAX_SPINS {
            return Err(damaged("it spins the password more often than is allowed"));
        }
        let integrity = child(root, "dataIntegrity")
            .map(|node| {
                Ok::<_, OpcError>((
                    blocks(node, "encryptedHmacKey")?,
                    blocks(node, "encryptedHmacValue")?,
                ))
            })
            .transpose()?;
        Ok(Self {
            data,
            password,
            spins,
            verifier_input: blocks(encryptor, "encryptedVerifierHashInput")?,
            verifier_value: blocks(encryptor, "encryptedVerifierHashValue")?,
            key_value: blocks(encryptor, "encryptedKeyValue")?,
            integrity,
        })
    }

    /// The intermediate key, or [`OpcError::WrongPassword`].
    fn secret(&self, password: &Password, progress: &dyn Progress) -> Result<Vec<u8>, OpcError> {
        let cipher = &self.password;
        let spun = cipher
            .hash
            .spun(&cipher.salt, password, self.spins, progress)?;
        let iv = hash::fitted(cipher.salt.clone(), BLOCK);
        let open = |block_key: &[u8], held: &[u8]| {
            let key = hash::fitted(cipher.hash.digest(&[&spun, block_key]), cipher.key);
            let mut held = held.to_vec();
            hash::cbc_decrypt(&key, &iv, &mut held)?;
            Ok::<_, OpcError>(held)
        };
        let input = open(&VERIFIER_INPUT, &self.verifier_input)?;
        let value = open(&VERIFIER_VALUE, &self.verifier_value)?;
        let short = || damaged("the password verifier is too short");
        let input = input.get(..cipher.salt.len()).ok_or_else(short)?;
        let value = value.get(..cipher.hash.size()).ok_or_else(short)?;
        if cipher.hash.digest(&[input]) != value {
            return Err(OpcError::WrongPassword);
        }
        let mut secret = open(&KEY_VALUE, &self.key_value)?;
        if secret.len() < self.data.key {
            return Err(damaged("the encrypted key is too short"));
        }
        secret.truncate(self.data.key);
        Ok(secret)
    }

    /// The vector for `block_key` (section 2.3.4.12).
    fn vector(&self, block_key: &[u8]) -> Vec<u8> {
        hash::fitted(self.data.hash.digest(&[&self.data.salt, block_key]), BLOCK)
    }

    /// Section 2.3.4.14: the HMAC of the whole stream, the size included.
    fn check(&self, secret: &[u8], stream: &[u8]) -> Result<bool, OpcError> {
        let Some((key, value)) = &self.integrity else {
            return Ok(false);
        };
        let hash = self.data.hash;
        let mut key = key.clone();
        hash::cbc_decrypt(secret, &self.vector(&HMAC_KEY), &mut key)?;
        // The key is as long as the salt the specification names, or as the
        // hash, which is what PowerPoint writes; zeros after it change no
        // HMAC.
        key.truncate(hash.size().max(self.data.salt.len()));
        let mut value = value.clone();
        hash::cbc_decrypt(secret, &self.vector(&HMAC_VALUE), &mut value)?;
        let value = value
            .get(..hash.size())
            .ok_or_else(|| damaged("the integrity value is too short"))?;
        if hash.hmac(&key, stream)? != value {
            return Err(OpcError::Altered);
        }
        Ok(true)
    }

    pub fn decrypt(
        &self,
        stream: &[u8],
        password: &Password,
        progress: &dyn Progress,
    ) -> Result<Opened, OpcError> {
        let secret = self.secret(password, progress)?;
        let checked = self.check(&secret, stream)?;
        let (size, data) = split(stream)?;
        let whole = size.next_multiple_of(BLOCK);
        let mut package = data.get(..whole).ok_or(OpcError::Altered)?.to_vec();
        for (number, segment) in package.chunks_mut(SEGMENT).enumerate() {
            if progress.is_cancelled() {
                return Err(OpcError::Cancelled);
            }
            let number = u32::try_from(number).map_err(|_| damaged("too many segments"))?;
            hash::cbc_decrypt(&secret, &self.vector(&number.to_le_bytes()), segment)?;
        }
        package.truncate(size);
        Ok(Opened {
            package,
            unchecked: !checked,
        })
    }
}

fn random<const N: usize>() -> Result<[u8; N], OpcError> {
    let mut held = [0u8; N];
    getrandom::fill(&mut held).map_err(OpcError::NoRandom)?;
    Ok(held)
}

/// The `EncryptionInfo` and `EncryptedPackage` streams of `package` under
/// `password`.
pub(super) fn encrypt(package: &[u8], password: &Password) -> Result<(Vec<u8>, Vec<u8>), OpcError> {
    let data_salt = random::<SALT>()?;
    let password_salt = random::<SALT>()?;
    let verifier = random::<SALT>()?;
    let secret = random::<{ KEY_BITS / 8 }>()?;
    // As long as the hash, as PowerPoint writes it.
    let hmac_key = random::<64>()?;

    let mut descriptor = Descriptor {
        data: Cipher {
            salt: data_salt.to_vec(),
            key: KEY_BITS / 8,
            hash: HASH,
        },
        password: Cipher {
            salt: password_salt.to_vec(),
            key: KEY_BITS / 8,
            hash: HASH,
        },
        spins: SPINS,
        verifier_input: Vec::new(),
        verifier_value: Vec::new(),
        key_value: Vec::new(),
        integrity: None,
    };

    let spun = HASH.spun(&password_salt, password, SPINS, &NoProgress)?;
    let seal = |block_key: &[u8], plain: &[u8]| {
        let key = hash::fitted(HASH.digest(&[&spun, block_key]), KEY_BITS / 8);
        let mut held = plain.to_vec();
        held.resize(held.len().next_multiple_of(BLOCK), 0);
        hash::cbc_encrypt(&key, &password_salt, &mut held)?;
        Ok::<_, OpcError>(held)
    };
    descriptor.verifier_input = seal(&VERIFIER_INPUT, &verifier)?;
    descriptor.verifier_value = seal(&VERIFIER_VALUE, &HASH.digest(&[&verifier]))?;
    descriptor.key_value = seal(&KEY_VALUE, &secret)?;

    let mut stream = (package.len() as u64).to_le_bytes().to_vec();
    let mut data = package.to_vec();
    data.resize(data.len().next_multiple_of(BLOCK), 0);
    for (number, segment) in data.chunks_mut(SEGMENT).enumerate() {
        let number = u32::try_from(number).map_err(|_| OpcError::TooLarge {
            what: "package to encrypt",
        })?;
        hash::cbc_encrypt(&secret, &descriptor.vector(&number.to_le_bytes()), segment)?;
    }
    stream.append(&mut data);

    let under = |block_key: &[u8], plain: &[u8]| {
        let mut held = plain.to_vec();
        held.resize(held.len().next_multiple_of(BLOCK), 0);
        hash::cbc_encrypt(&secret, &descriptor.vector(block_key), &mut held)?;
        Ok::<_, OpcError>(held)
    };
    let integrity = (
        under(&HMAC_KEY, &hmac_key)?,
        under(&HMAC_VALUE, &HASH.hmac(&hmac_key, &stream)?)?,
    );
    descriptor.integrity = Some(integrity);
    Ok((descriptor.write(), stream))
}

impl Descriptor {
    /// The `EncryptionInfo` stream, in PowerPoint's words.
    fn write(&self) -> Vec<u8> {
        let b = |bytes: &[u8]| BASE64.encode(bytes);
        let attributes = |c: &Cipher| {
            format!(
                "saltSize=\"{}\" blockSize=\"{BLOCK}\" keyBits=\"{}\" hashSize=\"{}\" \
                 cipherAlgorithm=\"AES\" cipherChaining=\"ChainingModeCBC\" \
                 hashAlgorithm=\"{HASH_NAME}\" saltValue=\"{}\"",
                c.salt.len(),
                c.key * 8,
                c.hash.size(),
                b(&c.salt),
            )
        };
        let integrity = self.integrity.as_ref().map_or_else(String::new, |(k, v)| {
            format!(
                "<dataIntegrity encryptedHmacKey=\"{}\" encryptedHmacValue=\"{}\"/>",
                b(k),
                b(v)
            )
        });
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
             <encryption xmlns=\"{NAMESPACE}\" xmlns:p=\"{PASSWORD_URI}\" \
             xmlns:c=\"http://schemas.microsoft.com/office/2006/keyEncryptor/certificate\">\
             <keyData {data}/>{integrity}<keyEncryptors>\
             <keyEncryptor uri=\"{PASSWORD_URI}\">\
             <p:encryptedKey spinCount=\"{spins}\" {password} \
             encryptedVerifierHashInput=\"{input}\" encryptedVerifierHashValue=\"{value}\" \
             encryptedKeyValue=\"{key}\"/></keyEncryptor></keyEncryptors></encryption>",
            data = attributes(&self.data),
            spins = self.spins,
            password = attributes(&self.password),
            input = b(&self.verifier_input),
            value = b(&self.verifier_value),
            key = b(&self.key_value),
        );
        let mut out = INFO_HEADER.to_vec();
        out.extend_from_slice(xml.as_bytes());
        out
    }
}
