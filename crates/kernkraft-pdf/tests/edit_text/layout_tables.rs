// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `GSUB` and `GPOS` tables written field by field (OpenType 1.9, "OpenType
//! Layout Common Table Formats", `GSUB` and `GPOS`), for test fonts whose
//! shaping each test states itself.

/// One lookup of a layout table: its type and one subtable.
pub struct Lookup {
    pub kind: u16,
    pub subtable: Vec<u8>,
}

/// A layout table: the scripts it lists, each with every feature, and the
/// features, each with one lookup.
pub struct Layout {
    pub scripts: Vec<[u8; 4]>,
    pub features: Vec<([u8; 4], Lookup)>,
}

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// `count` offsets to `parts`, after a head of `head` bytes, and the parts.
fn offsets_and_parts(head: usize, parts: &[Vec<u8>]) -> (Vec<u16>, Vec<u8>) {
    let mut at = head + 2 * parts.len();
    let mut offsets = Vec::new();
    let mut body = Vec::new();
    for part in parts {
        offsets.push(u16::try_from(at).unwrap());
        at += part.len();
        body.extend_from_slice(part);
    }
    (offsets, body)
}

/// Records of a tag and an offset, then what they point at.
fn tagged_list(entries: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut at = 2 + 6 * entries.len();
    let mut out = words(&[u16::try_from(entries.len()).unwrap()]);
    let mut body = Vec::new();
    for (tag, part) in entries {
        out.extend_from_slice(tag);
        out.extend(words(&[u16::try_from(at).unwrap()]));
        at += part.len();
        body.extend_from_slice(part);
    }
    out.extend(body);
    out
}

impl Layout {
    pub fn build(self) -> Vec<u8> {
        let count = u16::try_from(self.features.len()).unwrap();
        // A script whose default language system has every feature.
        let mut script = words(&[4, 0, 0, 0xFFFF, count]);
        script.extend(words(&(0..count).collect::<Vec<_>>()));
        let mut scripts: Vec<([u8; 4], Vec<u8>)> = self
            .scripts
            .iter()
            .map(|tag| (*tag, script.clone()))
            .collect();
        scripts.sort_by_key(|(tag, _)| *tag);
        let mut features: Vec<([u8; 4], Vec<u8>)> = self
            .features
            .iter()
            .zip(0u16..)
            .map(|((tag, _), lookup)| (*tag, words(&[0, 1, lookup])))
            .collect();
        features.sort_by_key(|(tag, _)| *tag);
        let lookups: Vec<Vec<u8>> = self
            .features
            .iter()
            .map(|(_, lookup)| {
                let mut out = words(&[lookup.kind, 0, 1, 8]);
                out.extend_from_slice(&lookup.subtable);
                out
            })
            .collect();
        let (offsets, body) = offsets_and_parts(2, &lookups);
        let mut lookup_list = words(&[count]);
        lookup_list.extend(words(&offsets));
        lookup_list.extend(body);

        let scripts = tagged_list(&scripts);
        let features = tagged_list(&features);
        let header = 10;
        let mut out = words(&[
            1,
            0,
            header,
            header + u16::try_from(scripts.len()).unwrap(),
            header + u16::try_from(scripts.len() + features.len()).unwrap(),
        ]);
        out.extend(scripts);
        out.extend(features);
        out.extend(lookup_list);
        out
    }
}

/// A coverage table, format 1, of `glyphs` in ascending order.
fn coverage(glyphs: &[u16]) -> Vec<u8> {
    let mut out = words(&[1, u16::try_from(glyphs.len()).unwrap()]);
    out.extend(words(glyphs));
    out
}

/// `GSUB` lookup type 1, format 2: each glyph of `pairs` becomes its mate.
pub fn single(pairs: &[(u16, u16)]) -> Lookup {
    let mut pairs = pairs.to_vec();
    pairs.sort_unstable();
    let count = u16::try_from(pairs.len()).unwrap();
    let mut subtable = words(&[2, 6 + 2 * count, count]);
    subtable.extend(words(&pairs.iter().map(|p| p.1).collect::<Vec<_>>()));
    subtable.extend(coverage(&pairs.iter().map(|p| p.0).collect::<Vec<_>>()));
    Lookup { kind: 1, subtable }
}

/// `GSUB` lookup type 4: `first` then `second` become `ligature`.
pub fn ligature(first: u16, second: u16, ligature: u16) -> Lookup {
    // Header (8 bytes), the set (4) with its one ligature (6), the coverage.
    let mut subtable = words(&[1, 18, 1, 8]);
    subtable.extend(words(&[1, 4]));
    subtable.extend(words(&[ligature, 2, second]));
    subtable.extend(coverage(&[first]));
    Lookup { kind: 4, subtable }
}

/// `GPOS` lookup type 2, format 1: the advance of `first` changes by
/// `adjust` before `second`.
pub fn kern_pair(first: u16, second: u16, adjust: i16) -> Lookup {
    // Header (12 bytes), the pair set (6), the coverage.
    let mut subtable = words(&[1, 18, 0x0004, 0, 1, 12]);
    subtable.extend(words(&[1, second, adjust as u16]));
    subtable.extend(coverage(&[first]));
    Lookup { kind: 2, subtable }
}

/// `GPOS` lookup type 4, format 1: the anchor of `mark` is put on the anchor
/// of `base`.
pub fn mark_to_base(
    base: u16,
    base_anchor: (i16, i16),
    mark: u16,
    mark_anchor: (i16, i16),
) -> Lookup {
    let anchor = |(x, y): (i16, i16)| words(&[1, x as u16, y as u16]);
    let mark_coverage = coverage(&[mark]);
    let base_coverage = coverage(&[base]);
    // Mark array: a count, one (class, offset) record, one anchor.
    let mut marks = words(&[1, 0, 6]);
    marks.extend(anchor(mark_anchor));
    // Base array: a count, one offset for the one class, one anchor.
    let mut bases = words(&[1, 4]);
    bases.extend(anchor(base_anchor));
    let header = 12;
    let at_base_coverage = header + mark_coverage.len();
    let at_marks = at_base_coverage + base_coverage.len();
    let at_bases = at_marks + marks.len();
    let mut subtable = words(&[
        1,
        u16::try_from(header).unwrap(),
        u16::try_from(at_base_coverage).unwrap(),
        1,
        u16::try_from(at_marks).unwrap(),
        u16::try_from(at_bases).unwrap(),
    ]);
    subtable.extend(mark_coverage);
    subtable.extend(base_coverage);
    subtable.extend(marks);
    subtable.extend(bases);
    Lookup { kind: 4, subtable }
}
