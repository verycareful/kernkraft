// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Password-protected packages (MS-OFFCRYPTO): agile encryption written and
//! read, standard encryption read, and the ways it fails told apart.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;

use aes::cipher::{Array, BlockCipherEncrypt, KeyInit};
use kernkraft_fs::{Expect, NoProgress};
use kernkraft_opc::cfb::{self, CompoundFile, Item};
use kernkraft_opc::{Limits, OpcError, Package, PartName, Password};
use sha1::{Digest, Sha1};

const PASSWORD: &str = "correct horse \u{e9}\u{4e2d}";
const BODY: &str = "application/xml";

fn password() -> Password {
    Password::new(PASSWORD)
}

/// A package with one part large enough to fill more than one encrypted
/// segment of 4096 bytes (section 2.3.4.15).
fn package() -> Package {
    let mut package = Package::empty(&Limits::default()).unwrap();
    let text: String = (0..3000).map(|i| format!("<a n=\"{i}\"/>")).collect();
    package
        .set_part(
            PartName::new("/big.xml").unwrap(),
            BODY,
            format!("<r>{text}</r>").into_bytes(),
        )
        .unwrap();
    package
}

fn parts(package: &Package) -> Vec<(String, Vec<u8>)> {
    package
        .parts()
        .map(|p| (p.as_str().to_owned(), package.part(p).unwrap().into_owned()))
        .collect()
}

fn save(package: &Package, path: &Path) {
    package.save(path, Expect::Anything, &|_| Ok(())).unwrap();
}

fn open(path: &Path, password: Option<&Password>) -> Result<Package, OpcError> {
    Package::open_with(path, password, &Limits::default(), &NoProgress)
}

fn opened(bytes: Vec<u8>, password: Option<&Password>) -> Result<Package, OpcError> {
    Package::from_bytes_with(bytes, password, &Limits::default(), &NoProgress)
}

fn protected() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("locked.pptx");
    let mut package = package();
    package.set_protection(Some(password()));
    save(&package, &path);
    (dir, path)
}

fn stream(file: &[u8], path: &[&str]) -> Vec<u8> {
    CompoundFile::read(file.to_vec(), &Limits::default())
        .unwrap()
        .stream(path)
        .unwrap()
        .unwrap()
}

#[test]
fn a_protected_package_opens_with_its_password() {
    let (_dir, path) = protected();
    assert!(std::fs::read(&path)
        .unwrap()
        .starts_with(&[0xD0, 0xCF, 0x11, 0xE0]));
    assert!(matches!(open(&path, None), Err(OpcError::Encrypted)));
    let back = open(&path, Some(&password())).unwrap();
    assert_eq!(parts(&back), parts(&package()));
    assert_eq!(back.protection(), Some(&password()));
    assert!(!back.integrity_unchecked());
}

#[test]
fn wrong_password_is_said() {
    let (_dir, path) = protected();
    for wrong in ["correct horse", "", "Correct horse \u{e9}\u{4e2d}"] {
        assert!(matches!(
            open(&path, Some(&Password::new(wrong))),
            Err(OpcError::WrongPassword)
        ));
    }
}

/// Section 2.3.4.14: the integrity check covers the whole encrypted package
/// stream, so a changed byte anywhere in it is found, and said to be damage
/// and not a wrong password.
#[test]
fn tampered_data_fails_its_check() {
    let (_dir, path) = protected();
    let file = std::fs::read(&path).unwrap();
    let package = stream(&file, &["EncryptedPackage"]);
    let at = |needle: &[u8]| {
        file.windows(needle.len())
            .position(|w| w == needle)
            .unwrap()
    };
    // The declared size, the first block and a block in the last segment.
    for offset in [0, 8, package.len() - 3] {
        let mut changed = file.clone();
        let start = at(&package[offset.min(package.len() - 16)..][..16]);
        let target = start + offset.saturating_sub(package.len() - 16);
        changed[target] ^= 1;
        let result = opened(changed, Some(&password())).map(|_| ());
        assert!(
            matches!(result, Err(OpcError::Altered)),
            "{offset}: {result:?}"
        );
    }
    let mut cut = file.clone();
    cut.truncate(file.len() - 4096);
    assert!(matches!(
        opened(cut, Some(&password())),
        Err(OpcError::Malformed { .. })
    ));
}

#[test]
fn a_password_never_appears_in_an_error_or_debug_text() {
    let secret = "zq7-kestrel-violin";
    let (_dir, path) = protected();
    let locked = Password::new(secret);
    let mut said = vec![format!("{locked:?}")];
    said.push(match open(&path, Some(&locked)) {
        Err(e) => format!("{e} {e:?}"),
        Ok(_) => unreachable!(),
    });
    let mut package = package();
    package.set_protection(Some(locked.clone()));
    said.push(format!("{package:?}"));
    for text in said {
        assert!(!text.contains(secret), "the password is in {text}");
    }
}

#[test]
fn saving_again_keeps_the_password_and_removing_it_writes_a_plain_package() {
    let (dir, path) = protected();
    let mut held = open(&path, Some(&password())).unwrap();
    let again = dir.path().join("again.pptx");
    save(&held, &again);
    assert!(matches!(open(&again, None), Err(OpcError::Encrypted)));
    held.set_protection(None);
    save(&held, &again);
    let plain = open(&again, None).unwrap();
    assert_eq!(parts(&plain), parts(&package()));
    assert_eq!(plain.protection(), None);
    // A password given for a file that needs none is not kept.
    let plain = open(&again, Some(&password())).unwrap();
    assert_eq!(plain.protection(), None);
}

#[test]
fn an_empty_password_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("no.pptx");
    let mut package = package();
    package.set_protection(Some(Password::new("")));
    assert!(matches!(
        package.save(&path, Expect::Anything, &|_| Ok(())),
        Err(OpcError::InvalidEdit { .. })
    ));
    assert!(!path.exists());
}

/// The data spaces streams as sections 2.1 and 2.3.4.1 to 2.3.4.3 lay them
/// out, and the agile descriptor of section 2.3.4.10 with the choices
/// PowerPoint makes: AES-256 in CBC mode, SHA-512 and 100000 spins.
#[test]
fn what_is_written_is_laid_out_as_the_specification_says() {
    let (_dir, path) = protected();
    let file = std::fs::read(&path).unwrap();
    let text = |s: &str| {
        let units: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut out = (units.len() as u32).to_le_bytes().to_vec();
        out.extend(&units);
        out.resize(out.len().next_multiple_of(4), 0);
        out
    };
    let numbers = |n: &[u32]| n.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    // Each version is a minor number after a major one.
    let one_zero = [1u16.to_le_bytes(), 0u16.to_le_bytes()].concat();

    let mut version = text("Microsoft.Container.DataSpaces");
    version.extend(one_zero.repeat(3));
    assert_eq!(stream(&file, &["\u{6}DataSpaces", "Version"]), version);

    let mut entry = numbers(&[1, 0]);
    entry.extend(text("EncryptedPackage"));
    entry.extend(text("StrongEncryptionDataSpace"));
    let mut map = numbers(&[8, 1, entry.len() as u32 + 4]);
    map.extend(entry);
    assert_eq!(stream(&file, &["\u{6}DataSpaces", "DataSpaceMap"]), map);

    let mut definition = numbers(&[8, 1]);
    definition.extend(text("StrongEncryptionTransform"));
    assert_eq!(
        stream(
            &file,
            &[
                "\u{6}DataSpaces",
                "DataSpaceInfo",
                "StrongEncryptionDataSpace"
            ]
        ),
        definition
    );

    let id = text("{FF9A3F03-56EF-4613-BDD5-5A41C1D07246}");
    let mut primary = numbers(&[id.len() as u32 + 8, 1]);
    primary.extend(id);
    primary.extend(text("Microsoft.Container.EncryptionTransform"));
    primary.extend(one_zero.repeat(3));
    // The encryption transform info, with no name for agile encryption.
    primary.extend(numbers(&[0, 0, 0, 4]));
    assert_eq!(
        stream(
            &file,
            &[
                "\u{6}DataSpaces",
                "TransformInfo",
                "StrongEncryptionTransform",
                "\u{6}Primary"
            ]
        ),
        primary
    );

    let info = stream(&file, &["EncryptionInfo"]);
    assert_eq!(info[..8], [4, 0, 4, 0, 0x40, 0, 0, 0]);
    let xml = std::str::from_utf8(&info[8..]).unwrap();
    for wanted in [
        "<keyData saltSize=\"16\" blockSize=\"16\" keyBits=\"256\" hashSize=\"64\" \
         cipherAlgorithm=\"AES\" cipherChaining=\"ChainingModeCBC\" hashAlgorithm=\"SHA512\"",
        "<p:encryptedKey spinCount=\"100000\" saltSize=\"16\" blockSize=\"16\" keyBits=\"256\"",
        "<dataIntegrity encryptedHmacKey=\"",
        "uri=\"http://schemas.microsoft.com/office/2006/keyEncryptor/password\"",
    ] {
        assert!(xml.contains(wanted), "{wanted} is not in {xml}");
    }
    // Section 2.3.4.4: the size, then whole blocks.
    let package = stream(&file, &["EncryptedPackage"]);
    let size = u64::from_le_bytes(package[..8].try_into().unwrap()) as usize;
    assert_eq!(package.len(), 8 + size.next_multiple_of(16));
}

/// Standard encryption (sections 2.3.4.5 to 2.3.4.9), built by hand: AES-128,
/// SHA-1 and 50000 spins.
fn standard(plain: &[u8], password: &str) -> Vec<u8> {
    let salt = [7u8; 16];
    let verifier = [9u8; 16];
    let mut hash = Sha1::new()
        .chain_update(salt)
        .chain_update(utf16(password))
        .finalize();
    for i in 0..50_000u32 {
        hash = Sha1::new()
            .chain_update(i.to_le_bytes())
            .chain_update(hash)
            .finalize();
    }
    let last = Sha1::new()
        .chain_update(hash)
        .chain_update(0u32.to_le_bytes())
        .finalize();
    let derived = |fill: u8| {
        let mut buffer = [fill; 64];
        for (b, h) in buffer.iter_mut().zip(last.iter()) {
            *b ^= h;
        }
        Sha1::digest(buffer)
    };
    let mut key = derived(0x36).to_vec();
    key.extend(derived(0x5C));
    key.truncate(16);
    let cipher = aes::Aes128::new_from_slice(&key).unwrap();
    let ecb = |data: &[u8]| {
        let mut out = data.to_vec();
        out.resize(out.len().next_multiple_of(16), 0);
        for block in out.chunks_mut(16) {
            let mut held = Array::try_from(&*block).unwrap();
            cipher.encrypt_block(&mut held);
            block.copy_from_slice(&held);
        }
        out
    };
    // fCryptoAPI and fAES.
    let flags: u32 = 0x04 | 0x20;
    let mut header = Vec::new();
    for field in [flags, 0, 0x660E, 0x8004, 128, 0x18, 0, 0] {
        header.extend(field.to_le_bytes());
    }
    header.extend(utf16(
        "Microsoft Enhanced RSA and AES Cryptographic Provider",
    ));
    header.extend([0, 0]);
    let mut info = [3u16.to_le_bytes(), 2u16.to_le_bytes()].concat();
    info.extend(flags.to_le_bytes());
    info.extend((header.len() as u32).to_le_bytes());
    info.extend(header);
    info.extend(16u32.to_le_bytes());
    info.extend(salt);
    info.extend(ecb(&verifier));
    info.extend(20u32.to_le_bytes());
    info.extend(ecb(&Sha1::digest(verifier)));
    let mut package = (plain.len() as u64).to_le_bytes().to_vec();
    package.extend(ecb(plain));
    cfb::write(&[
        Item::Stream {
            name: "EncryptionInfo".to_owned(),
            data: info,
        },
        Item::Stream {
            name: "EncryptedPackage".to_owned(),
            data: package,
        },
    ])
    .unwrap()
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn a_standard_encrypted_package_opens() {
    let plain = package().to_bytes().unwrap();
    let file = standard(&plain, PASSWORD);
    let back = opened(file.clone(), Some(&password())).unwrap();
    assert_eq!(parts(&back), parts(&package()));
    assert!(matches!(
        opened(file, Some(&Password::new("another"))),
        Err(OpcError::WrongPassword)
    ));
}

/// Writes the hand-made standard file for another program to check, where
/// `KERN_WRITE_STANDARD` names a path.
#[test]
#[ignore = "writes a file for a manual check"]
fn write_the_standard_file_out() {
    let path = std::env::var_os("KERN_WRITE_STANDARD").expect("KERN_WRITE_STANDARD");
    std::fs::write(path, standard(&package().to_bytes().unwrap(), PASSWORD)).unwrap();
}

/// Encryption Kern cannot open is named before a password is asked for.
#[test]
fn unsupported_encryption_is_said() {
    let with = |info: Vec<u8>| {
        cfb::write(&[
            Item::Stream {
                name: "EncryptionInfo".to_owned(),
                data: info,
            },
            Item::Stream {
                name: "EncryptedPackage".to_owned(),
                data: vec![0; 24],
            },
        ])
        .unwrap()
    };
    let agile = |xml: &str| {
        let mut info = vec![4, 0, 4, 0, 0x40, 0, 0, 0];
        info.extend(xml.as_bytes());
        info
    };
    let certificate_only = agile(
        "<encryption xmlns=\"http://schemas.microsoft.com/office/2006/encryption\">\
         <keyData saltSize=\"16\" blockSize=\"16\" keyBits=\"256\" hashSize=\"64\" \
         cipherAlgorithm=\"AES\" cipherChaining=\"ChainingModeCBC\" hashAlgorithm=\"SHA512\" \
         saltValue=\"AAAAAAAAAAAAAAAAAAAAAA==\"/><keyEncryptors/></encryption>",
    );
    for (info, part) in [
        (vec![4, 0, 3, 0, 0, 0, 0, 0], "extensible"),
        (certificate_only, "certificate"),
        (vec![1, 0, 1, 0], "version"),
    ] {
        for password in [None, Some(password())] {
            let result = opened(with(info.clone()), password.as_ref()).map(|_| ());
            match result {
                Err(OpcError::UnsupportedEncryption { what }) => {
                    assert!(what.contains(part), "{what}");
                }
                other => panic!("{part}: {other:?}"),
            }
        }
    }
}

/// Documents under rights management (section 2.2) cannot be opened offline.
#[test]
fn rights_management_is_said() {
    let file = cfb::write(&[
        Item::Stream {
            name: "EncryptedPackage".to_owned(),
            data: vec![0; 24],
        },
        Item::Storage {
            meta: [0; 36],
            name: "\u{6}DataSpaces".to_owned(),
            items: vec![Item::Storage {
                meta: [0; 36],
                name: "TransformInfo".to_owned(),
                items: vec![Item::Storage {
                    meta: [0; 36],
                    name: "DRMEncryptedTransform".to_owned(),
                    items: vec![],
                }],
            }],
        },
    ])
    .unwrap();
    match opened(file, None).map(|_| ()) {
        Err(OpcError::UnsupportedEncryption { what }) => {
            assert!(what.contains("rights management"), "{what}");
        }
        other => panic!("{other:?}"),
    }
}

/// PowerPoint's own encrypted deck. `KERN_REFERENCE_DIR` names the folder.
#[test]
#[ignore = "needs the private decks named by KERN_REFERENCE_DIR"]
fn powerpoints_protected_deck_opens() {
    let Some(folder) = std::env::var_os("KERN_REFERENCE_DIR") else {
        println!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let path = Path::new(&folder).join("made/password.pptx");
    let package = open(&path, Some(&Password::new("kern-test"))).unwrap();
    assert!(!package.integrity_unchecked());
    let slides = package
        .parts()
        .filter(|p| p.as_str().starts_with("/ppt/slides/slide"))
        .count();
    assert_eq!(slides, 2);
}

/// A compound file holding just the two streams decryption reads.
fn rebuilt(info: &[u8], package: &[u8]) -> Vec<u8> {
    let item = |name: &str, data: &[u8]| Item::Stream {
        name: name.to_owned(),
        data: data.to_vec(),
    };
    cfb::write(&[
        item("EncryptionInfo", info),
        item("EncryptedPackage", package),
    ])
    .unwrap()
}

#[test]
fn damaged_protected_packages_never_panic() {
    let (_dir, path) = protected();
    let file = std::fs::read(path).unwrap();
    let info = stream(&file, &["EncryptionInfo"]);
    let body = stream(&file, &["EncryptedPackage"]);
    let try_open = |bytes: Vec<u8>| {
        let _ = opened(bytes, Some(&password()));
    };
    assert!(opened(rebuilt(&info, &body), Some(&password())).is_ok());
    // Every try that reaches the key costs the whole spin count, so the
    // places damaged are a few dozen, not every byte.
    for at in (0..info.len()).step_by(info.len() / 40) {
        try_open(rebuilt(&info[..at], &body));
        let mut altered = info.clone();
        altered[at] ^= 0x1f;
        try_open(rebuilt(&altered, &body));
    }
    for at in [0, 1, 7, 8, 9, 4103, body.len() - 1] {
        try_open(rebuilt(&info, &body[..at]));
    }
    // The stream says how long the package is before encryption.
    for length in [u64::MAX, body.len() as u64 * 1000] {
        let mut altered = body.clone();
        altered[..8].copy_from_slice(&length.to_le_bytes());
        try_open(rebuilt(&info, &altered));
    }
    // A spin count past the specification's limit is refused, not spun.
    let text = String::from_utf8_lossy(&info[8..]).into_owned();
    let spun = text.replace("spinCount=\"100000\"", "spinCount=\"4294967295\"");
    assert_ne!(spun, text);
    let spun = [&info[..8], spun.as_bytes()].concat();
    assert!(opened(rebuilt(&spun, &body), Some(&password())).is_err());
    // The compound file's own header and sector tables.
    for at in (0..512)
        .step_by(16)
        .chain((512..file.len()).step_by(file.len() / 40))
    {
        try_open(file[..at].to_vec());
        let mut altered = file.clone();
        altered[at] ^= 0xff;
        try_open(altered);
    }
}
