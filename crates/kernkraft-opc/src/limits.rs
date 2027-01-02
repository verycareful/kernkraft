// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

/// Bounds on what a package may hold, so that a hostile file cannot exhaust
/// memory. The sizes are checked against what the archive declares, before
/// anything is unpacked.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Entries in the ZIP archive.
    pub max_entries: u32,
    /// Unpacked bytes of one entry.
    pub max_part: u64,
    /// Unpacked bytes of all entries together, and bytes of the file itself.
    pub max_total: u64,
    /// Unpacked bytes of all entries for each packed byte, for a package
    /// that unpacks to more than [`RATIO_CHECKED_ABOVE`].
    pub max_ratio: u32,
    /// How deep the elements of a part's XML may nest.
    pub max_xml_depth: u32,
    /// Elements of one part's XML. Bytes do not bound them: an element takes
    /// well over a hundred bytes once read, from as few as four of XML.
    pub max_xml_elements: u32,
}

/// Up to this much unpacked data the ratio is not looked at: a picture of one
/// colour packs a thousandfold, and this much memory is affordable whatever
/// the ratio.
pub(crate) const RATIO_CHECKED_ABOVE: u64 = 64 * MIB;

const MIB: u64 = 1024 * 1024;

impl Default for Limits {
    fn default() -> Self {
        Self {
            // The most a ZIP archive without ZIP64 records can count. A large
            // deck holds hundreds.
            max_entries: u32::from(u16::MAX),
            // One part is unpacked whole into memory, and the largest a deck
            // holds are its videos.
            max_part: 1024 * MIB,
            // The most a ZIP archive without ZIP64 records can describe.
            max_total: 4096 * MIB,
            // XML and pictures together pack about tenfold.
            max_ratio: 100,
            // roxmltree recurses once a level: see the XML checker's limit.
            max_xml_depth: kernkraft_syntax::XML_DEPTH_LIMIT as u32,
            // A million empty elements keep about 170 MB; eight million
            // stay within what a desktop can hold.
            max_xml_elements: 8_000_000,
        }
    }
}
