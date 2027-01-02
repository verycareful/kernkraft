// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Compound files (MS-CFB): what is written reads back, what is written is
//! laid out as the specification says, and a broken file ends in an error.

#![allow(clippy::unwrap_used)]

mod common;

use kernkraft_opc::cfb::{self, CompoundFile, Item};
use kernkraft_opc::{Limits, OpcError};

/// Mini stream cutoff (MS-CFB section 2.2): a shorter stream lies in the mini
/// stream.
const CUTOFF: usize = 4096;
const SECTOR: usize = 4096;
const NO_STREAM: u32 = 0xFFFF_FFFF;

fn stream(name: &str, data: Vec<u8>) -> Item {
    Item::Stream {
        name: name.to_owned(),
        data,
    }
}

fn storage(name: &str, items: Vec<Item>) -> Item {
    Item::Storage {
        meta: [0; 36],
        name: name.to_owned(),
        items,
    }
}

/// Bytes that show a sector read out of order.
fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| (i / 64 + i) as u8 ^ seed).collect()
}

fn tree() -> Vec<Item> {
    vec![
        stream("EncryptedPackage", pattern(3 * SECTOR + 17, 1)),
        stream("EncryptionInfo", pattern(1289, 2)),
        storage(
            "\u{6}DataSpaces",
            vec![
                stream("Version", pattern(76, 3)),
                stream("DataSpaceMap", pattern(112, 4)),
                storage(
                    "DataSpaceInfo",
                    vec![stream("StrongEncryptionDataSpace", pattern(64, 5))],
                ),
            ],
        ),
        stream("empty", Vec::new()),
        stream("just under", pattern(CUTOFF - 1, 6)),
        stream("at the cutoff", pattern(CUTOFF, 7)),
    ]
}

fn read(bytes: Vec<u8>) -> Result<CompoundFile, OpcError> {
    CompoundFile::read(bytes, &Limits::default())
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[test]
fn what_is_written_reads_back() {
    let file = read(cfb::write(&tree()).unwrap()).unwrap();
    let want: [(&[&str], Vec<u8>); 9] = [
        (&["EncryptedPackage"], pattern(3 * SECTOR + 17, 1)),
        (&["EncryptionInfo"], pattern(1289, 2)),
        (&["\u{6}DataSpaces", "Version"], pattern(76, 3)),
        (&["\u{6}DataSpaces", "DataSpaceMap"], pattern(112, 4)),
        (
            &[
                "\u{6}DataSpaces",
                "DataSpaceInfo",
                "StrongEncryptionDataSpace",
            ],
            pattern(64, 5),
        ),
        (&["empty"], Vec::new()),
        (&["just under"], pattern(CUTOFF - 1, 6)),
        (&["at the cutoff"], pattern(CUTOFF, 7)),
        // MS-CFB section 2.6.4: names are compared without regard to case.
        (&["encryptioninfo"], pattern(1289, 2)),
    ];
    for (path, bytes) in want {
        assert_eq!(file.stream(path).unwrap(), Some(bytes), "{path:?}");
    }
    assert_eq!(file.stream(&["Absent"]).unwrap(), None);
    assert!(file.is_storage(&["\u{6}DataSpaces", "DataSpaceInfo"]));
    assert!(!file.is_storage(&["EncryptionInfo"]));
    assert!(file.is_stream(&["EncryptionInfo"]) && file.is_stream(&["empty"]));
    assert!(!file.is_stream(&["\u{6}DataSpaces"]) && !file.is_stream(&["Absent"]));
    assert_eq!(file.stream(&["\u{6}DataSpaces"]).unwrap(), None);
}

/// MS-CFB sections 2.2 and 2.6: version 4, 4096-byte sectors, the root first
/// and each storage's children in a red-black tree ordered by name length and
/// then by the uppercase name.
#[test]
fn the_layout_is_the_specifications() {
    let bytes = cfb::write(&tree()).unwrap();
    assert_eq!(
        &bytes[..8],
        [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]
    );
    assert_eq!(&bytes[24..34], [0x3E, 0, 4, 0, 0xFE, 0xFF, 12, 0, 6, 0]);
    assert_eq!(u32_at(&bytes, 56), 4096);
    assert_eq!(bytes.len() % SECTOR, 0);
    assert!(bytes[512..SECTOR].iter().all(|&b| b == 0));

    let directory = (u32_at(&bytes, 48) as usize + 1) * SECTOR;
    let entry = |id: u32| &bytes[directory + id as usize * 128..][..128];
    let name = |id: u32| {
        let e = entry(id);
        let len = usize::from(u16::from_le_bytes([e[64], e[65]]));
        let units: Vec<u16> = e[..len - 2]
            .chunks(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        String::from_utf16(&units).unwrap()
    };
    assert_eq!(name(0), "Root Entry");
    assert_eq!(entry(0)[66], 5);

    // Walk the root's children and check the order and the colouring.
    fn walk<'a>(
        entry: &dyn Fn(u32) -> &'a [u8],
        name: &dyn Fn(u32) -> String,
        id: u32,
        red_above: bool,
        out: &mut Vec<String>,
    ) -> usize {
        if id == NO_STREAM {
            return 1;
        }
        let e = entry(id);
        let red = e[67] == 0;
        assert!(!(red && red_above), "two red in a row");
        let left = walk(entry, name, u32_at(e, 68), red, out);
        out.push(name(id));
        let right = walk(entry, name, u32_at(e, 72), red, out);
        assert_eq!(left, right, "black heights differ at {}", name(id));
        left + usize::from(!red)
    }
    let mut names = Vec::new();
    walk(
        &|id| entry(id),
        &|id| name(id),
        u32_at(entry(0), 76),
        false,
        &mut names,
    );
    assert_eq!(
        names,
        [
            "empty",
            "just under",
            "\u{6}DataSpaces",
            "at the cutoff",
            "EncryptionInfo",
            "EncryptedPackage",
        ]
    );
}

#[test]
fn names_the_specification_bars_are_refused() {
    let long = "n".repeat(32);
    for name in ["", long.as_str(), "a/b", "a\\b", "a:b", "a!b"] {
        let out = cfb::write(&[stream(name, vec![1])]);
        assert!(matches!(out, Err(OpcError::InvalidEdit { .. })), "{name:?}");
    }
    let twice = cfb::write(&[stream("a", vec![1]), stream("A", vec![2])]);
    assert!(matches!(twice, Err(OpcError::InvalidEdit { .. })));
}

/// A hand-made version 3 file holding one short stream reads.
#[test]
fn a_version_3_file_reads() {
    let file = read(common::compound("PowerPoint Document")).unwrap();
    assert_eq!(
        file.stream(&["PowerPoint Document"]).unwrap(),
        Some(b"short".to_vec())
    );
}

/// The FAT sector of the hand-made file lies in its second 512 bytes.
const HAND_FAT: usize = 512;
const HAND_DIRECTORY: usize = 1024;

fn refused(bytes: Vec<u8>, what: &str) {
    let result = read(bytes)
        .and_then(|file| file.stream(&["PowerPoint Document"]))
        .map(|found| found.map(|bytes| bytes.len()));
    assert!(
        matches!(result, Err(OpcError::Malformed { .. })),
        "{what}: {result:?}"
    );
}

#[test]
fn fat_cycles_end() {
    // The directory chain leads back to itself.
    let mut bytes = common::compound("PowerPoint Document");
    bytes[HAND_FAT + 4..HAND_FAT + 8].copy_from_slice(&1u32.to_le_bytes());
    refused(bytes, "directory chain");
    // A chain that leaves the file.
    let mut bytes = common::compound("PowerPoint Document");
    bytes[HAND_FAT + 4..HAND_FAT + 8].copy_from_slice(&900u32.to_le_bytes());
    refused(bytes, "outside the file");
    // Two directory entries that lead to each other.
    let mut bytes = common::compound("PowerPoint Document");
    bytes[HAND_DIRECTORY + 128 + 68..HAND_DIRECTORY + 128 + 72]
        .copy_from_slice(&1u32.to_le_bytes());
    refused(bytes, "directory tree");
    // The mini stream's chain leads back to itself.
    let mut bytes = cfb::write(&[stream("PowerPoint Document", pattern(9000, 1))]).unwrap();
    let fat = (u32_at(&bytes, 76) as usize + 1) * SECTOR;
    let directory = (u32_at(&bytes, 48) as usize + 1) * SECTOR;
    let start = u32_at(&bytes, directory + 128 + 116) as usize;
    bytes[fat + (start + 1) * 4..fat + (start + 2) * 4]
        .copy_from_slice(&(start as u32).to_le_bytes());
    refused(bytes, "stream chain");
}

#[test]
fn what_is_cut_or_wrong_is_an_error() {
    let whole = cfb::write(&tree()).unwrap();
    for cut in [8, 100, 512, SECTOR, whole.len() / 2, whole.len() - SECTOR] {
        let mut bytes = whole.clone();
        bytes.truncate(cut);
        let result = read(bytes).map(|_| ());
        assert!(
            matches!(result, Err(OpcError::Malformed { .. })),
            "{cut}: {result:?}"
        );
    }
    // Every header field turned over, one at a time: an error or the same
    // streams, never a panic.
    for at in 24..512 {
        let mut bytes = whole.clone();
        bytes[at] ^= 0xFF;
        if let Ok(file) = read(bytes) {
            let _ = file.stream(&["at the cutoff"]);
        }
    }
    for at in (SECTOR..whole.len()).step_by(61) {
        let mut bytes = whole.clone();
        bytes[at] ^= 0xFF;
        if let Ok(file) = read(bytes) {
            let _ = file.stream(&["EncryptedPackage"]);
            let _ = file.stream(&["\u{6}DataSpaces", "Version"]);
        }
    }
}

#[test]
fn a_storages_class_and_times_survive_a_rewrite() {
    let mut meta = [0u8; 36];
    for (at, byte) in meta.iter_mut().enumerate() {
        *byte = at as u8 + 1;
    }
    let items = [Item::Storage {
        name: "Form".to_string(),
        items: Vec::new(),
        meta,
    }];
    let bytes = cfb::write(&items).unwrap();
    let file = read(bytes).unwrap();
    assert_eq!(file.items().unwrap(), items);
}
