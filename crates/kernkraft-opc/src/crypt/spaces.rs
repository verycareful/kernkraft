// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The data spaces storage an encrypted document carries (MS-OFFCRYPTO
//! sections 2.1 and 2.3.4.1 to 2.3.4.3), which names the transform its
//! package went through.

use crate::cfb::Item;

/// Reader, updater and writer version 1.0 (section 2.1.4), each a major and a
/// minor number.
const VERSIONS: [u8; 12] = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
const SPACE: &str = "StrongEncryptionDataSpace";
const TRANSFORM: &str = "StrongEncryptionTransform";
const TRANSFORM_ID: &str = "{FF9A3F03-56EF-4613-BDD5-5A41C1D07246}";
const TRANSFORM_NAME: &str = "Microsoft.Container.EncryptionTransform";

/// A length-prefixed UTF-16 string padded to four bytes (section 2.1.2).
fn text(value: &str) -> Vec<u8> {
    let units: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = (units.len() as u32).to_le_bytes().to_vec();
    out.extend(units);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

fn numbers(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn stream(name: &str, data: Vec<u8>) -> Item {
    Item::Stream {
        name: name.to_owned(),
        data,
    }
}

fn storage_of(name: &str, items: Vec<Item>) -> Item {
    Item::Storage {
        meta: [0; 36],
        name: name.to_owned(),
        items,
    }
}

/// The `\x06DataSpaces` storage.
pub(super) fn storage() -> Item {
    let mut version = text("Microsoft.Container.DataSpaces");
    version.extend(VERSIONS);

    // One entry: the stream it covers and the data space it is in.
    let mut entry = numbers(&[1, 0]);
    entry.extend(text(super::PACKAGE));
    entry.extend(text(SPACE));
    let mut map = numbers(&[8, 1, entry.len() as u32 + 4]);
    map.extend(entry);

    let mut definition = numbers(&[8, 1]);
    definition.extend(text(TRANSFORM));

    // The transform's header (section 2.1.8), whose length is counted up to
    // its name, then the encryption transform information (section 2.1.9) as
    // PowerPoint writes it for agile encryption: no name, no block size, no
    // mode and the reserved value.
    let id = text(TRANSFORM_ID);
    let mut primary = numbers(&[id.len() as u32 + 8, 1]);
    primary.extend(id);
    primary.extend(text(TRANSFORM_NAME));
    primary.extend(VERSIONS);
    primary.extend(numbers(&[0, 0, 0, 4]));

    storage_of(
        "\u{6}DataSpaces",
        vec![
            stream("Version", version),
            stream("DataSpaceMap", map),
            storage_of("DataSpaceInfo", vec![stream(SPACE, definition)]),
            storage_of(
                "TransformInfo",
                vec![storage_of(TRANSFORM, vec![stream("\u{6}Primary", primary)])],
            ),
        ],
    )
}
