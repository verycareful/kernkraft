// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The stored form of a label, a command button and a text box (MS-OFORMS
//! sections 2.2.1, 2.2.4 and 2.2.5): a block of the properties that differ
//! from their defaults, whatever pictures it carries, then the font in a
//! block of its own. A block is read into its properties and written back
//! from them; what follows it is kept byte for byte.

use std::collections::BTreeMap;

/// One property of a block, by the bit of the mask that says it is there.
#[derive(Debug, Clone, Copy)]
enum Held {
    /// A number of this many bytes in the data block.
    Number(usize),
    /// A count in the data block, and the letters in the extra block.
    Text,
    /// Eight bytes of the extra block: a width and a height.
    Size,
    /// The bit itself says it all.
    Flag,
}

/// The properties of one kind of block.
#[derive(Debug)]
pub(super) struct Shape {
    /// Bytes of the mask.
    mask: usize,
    /// By bit, in the order the data block holds them.
    data: &'static [(u8, Held)],
    /// The bits whose values the extra block holds, in its order.
    extra: &'static [u8],
}

pub(super) const LABEL: Shape = Shape {
    mask: 4,
    data: &[
        (0, Held::Number(4)),
        (1, Held::Number(4)),
        (2, Held::Number(4)),
        (3, Held::Text),
        (4, Held::Number(4)),
        (5, Held::Size),
        (6, Held::Number(1)),
        (7, Held::Number(4)),
        (8, Held::Number(2)),
        (9, Held::Number(2)),
        (10, Held::Number(2)),
        (11, Held::Number(2)),
        (12, Held::Number(2)),
    ],
    extra: &[3, 5],
};

pub(super) const BUTTON: Shape = Shape {
    mask: 4,
    data: &[
        (0, Held::Number(4)),
        (1, Held::Number(4)),
        (2, Held::Number(4)),
        (3, Held::Text),
        (4, Held::Number(4)),
        (5, Held::Size),
        (6, Held::Number(1)),
        (7, Held::Number(2)),
        (8, Held::Number(2)),
        (9, Held::Flag),
        (10, Held::Number(2)),
    ],
    extra: &[3, 5],
};

/// `MorphDataControl`, which a text box is one of.
pub(super) const MORPH: Shape = Shape {
    mask: 8,
    data: &[
        (0, Held::Number(4)),
        (1, Held::Number(4)),
        (2, Held::Number(4)),
        (3, Held::Number(4)),
        (4, Held::Number(1)),
        (5, Held::Number(1)),
        (6, Held::Number(1)),
        (7, Held::Number(1)),
        (8, Held::Size),
        (9, Held::Number(2)),
        (10, Held::Number(4)),
        (11, Held::Number(2)),
        (12, Held::Number(2)),
        (13, Held::Number(2)),
        (14, Held::Number(2)),
        (15, Held::Number(2)),
        (16, Held::Number(1)),
        (17, Held::Number(1)),
        (18, Held::Number(1)),
        (20, Held::Number(1)),
        (21, Held::Number(1)),
        (22, Held::Text),
        (23, Held::Text),
        (24, Held::Number(4)),
        (25, Held::Number(4)),
        (26, Held::Number(4)),
        (27, Held::Number(2)),
        (28, Held::Number(2)),
        (29, Held::Number(2)),
        (31, Held::Flag),
        (32, Held::Text),
    ],
    extra: &[8, 22, 23, 32],
};

const FONT: Shape = Shape {
    mask: 4,
    data: &[
        (0, Held::Text),
        (1, Held::Number(4)),
        (2, Held::Number(4)),
        (4, Held::Number(1)),
        (5, Held::Number(1)),
        (6, Held::Number(1)),
        (7, Held::Number(2)),
    ],
    extra: &[0],
};

/// A block's version: minor 0, major 2.
const VERSION: [u8; 2] = [0, 2];
/// The version and the block's length.
const HEADER: usize = 4;
/// Set in a count of bytes whose letters take one byte each.
const COMPRESSED: u32 = 0x8000_0000;

/// A block read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Block {
    pub mask: u64,
    pub numbers: BTreeMap<u8, u32>,
    pub texts: BTreeMap<u8, String>,
    /// In hundredths of a millimetre.
    pub size: Option<(i32, i32)>,
    /// Each text as the file stores it, with its count.
    stored: BTreeMap<u8, (u32, Vec<u8>)>,
    /// What the block holds after its last property.
    tail: Vec<u8>,
}

impl Block {
    pub fn has(&self, bit: u8) -> bool {
        self.mask & (1 << bit) != 0
    }

    pub fn set_number(&mut self, bit: u8, value: u32) {
        self.mask |= 1 << bit;
        self.numbers.insert(bit, value);
    }

    pub fn set_text(&mut self, bit: u8, value: &str) {
        self.mask |= 1 << bit;
        self.texts.insert(bit, value.to_owned());
    }
}

/// Reads the bytes of a block from its start, each number at a multiple of its
/// own length.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let held = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(held)
    }

    fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn number(&mut self, length: usize) -> Option<u32> {
        self.align(length);
        let mut whole = [0; 4];
        whole.get_mut(..length)?.copy_from_slice(self.take(length)?);
        Some(u32::from_le_bytes(whole))
    }

    fn text(&mut self, count: u32) -> Option<String> {
        let length = usize::try_from(count & !COMPRESSED).ok()?;
        let bytes = self.take(length)?;
        self.align(4);
        Some(decoded(count, bytes))
    }
}

/// The text `bytes` spell, as their count says they do.
fn decoded(count: u32, bytes: &[u8]) -> String {
    if count & COMPRESSED != 0 {
        return bytes.iter().map(|&b| char::from(b)).collect();
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    String::from_utf16_lossy(&units)
}

/// The block of `shape` at the start of `bytes`, and what follows it.
pub(super) fn read<'a>(shape: &Shape, bytes: &'a [u8]) -> Option<(Block, &'a [u8])> {
    let (version, rest) = bytes.split_at_checked(2)?;
    if version != VERSION {
        return None;
    }
    let (length, rest) = rest.split_at_checked(2)?;
    let length = usize::from(u16::from_le_bytes([length[0], length[1]]));
    let (body, after) = rest.split_at_checked(length)?;
    let mut reader = Reader { bytes: body, at: 0 };
    let mut whole = [0; 8];
    whole
        .get_mut(..shape.mask)?
        .copy_from_slice(reader.take(shape.mask)?);
    let mut block = Block {
        mask: u64::from_le_bytes(whole),
        ..Block::default()
    };
    // A property this does not know would put every later one out of place.
    let known = shape.data.iter().fold(0u64, |all, (bit, _)| all | 1 << bit);
    if block.mask & !known != 0 {
        return None;
    }
    let mut counts = BTreeMap::new();
    let mask = block.mask;
    let said = |bit: u8| mask & (1 << bit) != 0;
    for &(bit, held) in shape.data.iter().filter(|(bit, _)| said(*bit)) {
        match held {
            Held::Number(length) => {
                block.numbers.insert(bit, reader.number(length)?);
            }
            Held::Text => {
                counts.insert(bit, reader.number(4)?);
            }
            Held::Size | Held::Flag => {}
        }
    }
    reader.align(4);
    for &bit in shape.extra.iter().filter(|&&bit| said(bit)) {
        match counts.get(&bit) {
            Some(&count) => {
                let start = reader.at;
                block.texts.insert(bit, reader.text(count)?);
                let length = usize::try_from(count & !COMPRESSED).ok()?;
                let bytes = body.get(start..start + length)?;
                block.stored.insert(bit, (count, bytes.to_vec()));
            }
            None => {
                let width = i32::from_le_bytes(reader.take(4)?.try_into().ok()?);
                let height = i32::from_le_bytes(reader.take(4)?.try_into().ok()?);
                block.size = Some((width, height));
            }
        }
    }
    block.tail = body.get(reader.at..).unwrap_or_default().to_vec();
    Some((block, after))
}

fn pad(out: &mut Vec<u8>, to: usize) {
    out.resize(out.len().next_multiple_of(to), 0);
}

/// One byte a letter where every letter fits one, else two.
fn letters(text: &str) -> (u32, Vec<u8>) {
    let narrow: Option<Vec<u8>> = text.chars().map(|c| u8::try_from(c).ok()).collect();
    let (flag, bytes) = match narrow {
        Some(bytes) => (COMPRESSED, bytes),
        None => (0, text.encode_utf16().flat_map(u16::to_le_bytes).collect()),
    };
    // A block's length is far below the flag.
    (bytes.len() as u32 | flag, bytes)
}

/// The count and bytes of the text at `bit`: as the file stores them while
/// they still spell it, so that a text nothing changed keeps its bytes.
fn spelled(block: &Block, bit: u8) -> Option<(u32, Vec<u8>)> {
    let text = block.texts.get(&bit)?;
    Some(match block.stored.get(&bit) {
        Some((count, bytes)) if decoded(*count, bytes) == *text => (*count, bytes.clone()),
        _ => letters(text),
    })
}

/// `block` written as `shape` is, or `None` where it is longer than a block
/// can say.
pub(super) fn write(shape: &Shape, block: &Block) -> Option<Vec<u8>> {
    let mut body = block.mask.to_le_bytes()[..shape.mask].to_vec();
    for &(bit, held) in shape.data.iter().filter(|(bit, _)| block.has(*bit)) {
        match held {
            Held::Number(length) => {
                pad(&mut body, length);
                let value = block.numbers.get(&bit)?.to_le_bytes();
                body.extend_from_slice(&value[..length]);
            }
            Held::Text => {
                pad(&mut body, 4);
                let (count, _) = spelled(block, bit)?;
                body.extend_from_slice(&count.to_le_bytes());
            }
            Held::Size | Held::Flag => {}
        }
    }
    pad(&mut body, 4);
    for &bit in shape.extra.iter().filter(|&&bit| block.has(bit)) {
        match spelled(block, bit) {
            Some((_, bytes)) => {
                body.extend_from_slice(&bytes);
                pad(&mut body, 4);
            }
            None => {
                let (width, height) = block.size?;
                body.extend_from_slice(&width.to_le_bytes());
                body.extend_from_slice(&height.to_le_bytes());
            }
        }
    }
    body.extend_from_slice(&block.tail);
    let length = u16::try_from(body.len()).ok()?;
    let mut out = Vec::with_capacity(HEADER + body.len());
    out.extend_from_slice(&VERSION);
    out.extend_from_slice(&length.to_le_bytes());
    out.extend(body);
    Some(out)
}

/// The class and preamble before a stored picture, and the picture's length
/// (MS-OFORMS section 2.4.8).
const PICTURE_HEADER: usize = 16 + 4;

/// The font block after `pictures` stored pictures.
pub(super) fn font(after: &[u8], pictures: usize) -> Option<Block> {
    let mut rest = after;
    for _ in 0..pictures {
        let length = rest.get(PICTURE_HEADER..PICTURE_HEADER + 4)?;
        let length = usize::try_from(u32::from_le_bytes(length.try_into().ok()?)).ok()?;
        rest = rest.get((PICTURE_HEADER + 4).checked_add(length)?..)?;
    }
    read(&FONT, rest).map(|(block, _)| block)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_block_nothing_changed_is_written_as_it_was() {
        let shape = Shape {
            mask: 4,
            data: &[(0, Held::Text)],
            extra: &[0],
        };
        // Two letters stored two bytes each, a lone surrogate among them,
        // and four bytes past the last property.
        let mut bytes = VERSION.to_vec();
        bytes.extend_from_slice(&[16, 0, 1, 0, 0, 0, 4, 0, 0, 0]);
        bytes.extend_from_slice(&[b'a', 0, 0, 0xD8, 9, 9, 9, 9]);
        let (block, _) = read(&shape, &bytes).unwrap();
        assert_eq!(write(&shape, &block).unwrap(), bytes);
    }
}
