// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! LZCOMP, the compressor of MicroType Express (MTX 3 and the sample code of
//! MTX Appendix C): LZ77 with three adaptive Huffman trees, a history that
//! starts with fixed data, and an optional run-length pass.

use crate::TypesetError;

/// The bits of a length symbol and of a distance symbol.
const LENGTH_BITS: u32 = 3;
const DISTANCE_BITS: u32 = 3;
/// The high bit of a length symbol says another follows; the others are
/// digits of the length.
const LENGTH_MORE: usize = 1 << (LENGTH_BITS - 1);
const LENGTH_DIGITS: u32 = LENGTH_BITS - 1;
/// The shortest copy, and the distance from which the shortest is one longer.
const MIN_LENGTH: usize = 2;
const FAR_DISTANCE: usize = 512;
/// The bytes a block's history holds before its first byte of output.
const PRELOAD: usize = 2 * 32 * 96 + 4 * 256;
/// The range of symbols whose tree starts weighted as the sample code weighs
/// its symbol tree: more than a byte's worth and less than two.
const SKEWED_RANGES: std::ops::Range<usize> = 257..512;
const ROOT: usize = 1;

fn broken(why: &'static str) -> TypesetError {
    TypesetError::EmbeddedFont(why)
}

/// Bits from the first byte's most significant on.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<bool, TypesetError> {
        let byte = self
            .data
            .get(self.at / 8)
            .ok_or(broken("its compressed data ends too soon"))?;
        let bit = byte >> (7 - self.at % 8) & 1 != 0;
        self.at += 1;
        Ok(bit)
    }

    fn value(&mut self, bits: u32) -> Result<usize, TypesetError> {
        (0..bits).try_fold(0, |v, _| Ok(v << 1 | usize::from(self.bit()?)))
    }
}

#[derive(Clone, Copy)]
struct Node {
    up: usize,
    children: [usize; 2],
    /// The symbol of a leaf; `None` for a branch.
    symbol: Option<usize>,
    weight: u64,
}

/// An adaptive Huffman tree, its nodes kept in the order of their weights.
struct Tree {
    /// Node 0 is not used, node 1 is the root.
    nodes: Vec<Node>,
    /// The leaf of each symbol.
    leaves: Vec<usize>,
}

impl Tree {
    fn new(range: usize) -> Tree {
        let mut nodes: Vec<Node> = (0..2 * range)
            .map(|i| Node {
                up: i / 2,
                children: [2 * i, 2 * i + 1],
                symbol: i.checked_sub(range),
                weight: 1,
            })
            .collect();
        for i in (ROOT..range).rev() {
            nodes[i].weight = nodes[2 * i].weight + nodes[2 * i + 1].weight;
        }
        let mut tree = Tree {
            nodes,
            leaves: (range..2 * range).collect(),
        };
        if SKEWED_RANGES.contains(&range) {
            tree.weigh(256, 1);
            tree.weigh(257, 1);
            tree.weigh(range - 3, 12);
            tree.weigh(range - 2, 6);
        } else {
            for _ in 0..2 {
                (0..range).for_each(|symbol| tree.weigh(symbol, 1));
            }
        }
        tree
    }

    fn weigh(&mut self, symbol: usize, times: usize) {
        for _ in 0..times {
            self.update(self.leaves[symbol]);
        }
    }

    /// Adds one to the weight of `a` and its ancestors, moving each first to
    /// the front of the nodes of its weight.
    fn update(&mut self, mut a: usize) {
        while a != ROOT {
            let weight = self.nodes[a].weight;
            let mut b = a - 1;
            if self.nodes[b].weight == weight {
                while b > ROOT && self.nodes[b - 1].weight == weight {
                    b -= 1;
                }
                if b > ROOT {
                    self.swap(a, b);
                    a = b;
                }
            }
            self.nodes[a].weight = weight + 1;
            a = self.nodes[a].up;
        }
        self.nodes[ROOT].weight += 1;
    }

    /// Exchanges the subtrees at `a` and `b`, each keeping its parent.
    fn swap(&mut self, a: usize, b: usize) {
        let (up_a, up_b) = (self.nodes[a].up, self.nodes[b].up);
        self.nodes.swap(a, b);
        self.nodes[a].up = up_a;
        self.nodes[b].up = up_b;
        for n in [a, b] {
            match self.nodes[n].symbol {
                Some(symbol) => self.leaves[symbol] = n,
                None => {
                    let [left, right] = self.nodes[n].children;
                    self.nodes[left].up = n;
                    self.nodes[right].up = n;
                }
            }
        }
    }

    fn read(&mut self, bits: &mut Bits<'_>) -> Result<usize, TypesetError> {
        let mut a = ROOT;
        loop {
            a = self.nodes[a].children[usize::from(bits.bit()?)];
            if let Some(symbol) = self.nodes[a].symbol {
                self.update(a);
                return Ok(symbol);
            }
        }
    }
}

/// The history before the first byte of output (`InitializeModel`).
fn preload() -> Vec<u8> {
    let mut history = Vec::with_capacity(PRELOAD);
    for k in 0..32 {
        for j in 0..96 {
            history.extend([k, j]);
        }
    }
    for j in 0..=u8::MAX {
        history.extend([j; 4]);
    }
    history
}

/// The bytes of one compressed block, no longer than `max`. `version` is the
/// file's: version 1 has no run-length pass.
pub(super) fn unpack(block: &[u8], version: u8, max: usize) -> Result<Vec<u8>, TypesetError> {
    let mut bits = Bits { data: block, at: 0 };
    let run_lengths = version != 1 && bits.bit()?;
    let mut distances = Tree::new(1 << DISTANCE_BITS);
    let mut lengths = Tree::new(1 << LENGTH_BITS);
    let length = bits.value(24)?;
    // The number of distance symbols a copy may take, and the symbols after
    // the literal bytes: a length's start for each number, then the copies of
    // one byte from two, four and six back.
    let mut ranges = 1;
    while (1usize << (DISTANCE_BITS * ranges)) < length {
        ranges += 1;
    }
    let dup2 = 256 + (1 << LENGTH_BITS) * ranges as usize;
    let mut symbols = Tree::new(dup2 + 3);

    let mut history = preload();
    let end = PRELOAD + length;
    while history.len() < end {
        let symbol = symbols.read(&mut bits)?;
        if let Ok(literal) = u8::try_from(symbol) {
            history.push(literal);
        } else if symbol >= dup2 {
            let back = 2 * (symbol - dup2) + 2;
            history.push(history[history.len() - back]);
        } else {
            let code = symbol - 256;
            let distance_symbols = (code >> LENGTH_BITS) + 1;
            let mut digit = code & ((1 << LENGTH_BITS) - 1);
            let mut copy = 0usize;
            loop {
                copy = copy << LENGTH_DIGITS | digit & (LENGTH_MORE - 1);
                if digit & LENGTH_MORE == 0 {
                    break;
                }
                if copy > length {
                    return Err(broken("a copy is longer than the data"));
                }
                digit = lengths.read(&mut bits)?;
            }
            let mut distance = 0usize;
            for _ in 0..distance_symbols {
                distance = distance << DISTANCE_BITS | distances.read(&mut bits)?;
            }
            distance += 1;
            copy += MIN_LENGTH + usize::from(distance >= FAR_DISTANCE);
            // The distance runs to the copy's last byte, so a copy never
            // overlaps what it writes.
            let start = history
                .len()
                .checked_sub(distance + copy - 1)
                .ok_or(broken("a copy starts before the history"))?;
            if history.len() + copy > end {
                return Err(broken("a copy runs past the end of the data"));
            }
            history.extend_from_within(start..start + copy);
        }
    }
    let packed = history.split_off(PRELOAD);
    if run_lengths {
        expand(&packed, max)
    } else {
        Ok(packed)
    }
}

/// Undoes the run-length pass: the first byte is the escape; an escape is
/// followed by 0 for itself, or by a count and the byte to repeat.
fn expand(packed: &[u8], max: usize) -> Result<Vec<u8>, TypesetError> {
    let mut bytes = packed.iter().copied();
    let Some(escape) = bytes.next() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(packed.len().min(max));
    while let Some(byte) = bytes.next() {
        if byte != escape {
            out.push(byte);
        } else {
            let count = bytes.next().ok_or(broken("a run ends too soon"))?;
            if count == 0 {
                out.push(escape);
            } else {
                let value = bytes.next().ok_or(broken("a run ends too soon"))?;
                out.resize(out.len() + usize::from(count), value);
            }
        }
        if out.len() > max {
            return Err(broken("it is larger than any font this reads"));
        }
    }
    Ok(out)
}
