// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! VBA's compression ([MS-OVBA] section 2.4.1): chunks of up to 4096 bytes,
//! each either raw or a run of literal bytes and copies of earlier ones.

/// The byte every compressed container starts with (section 2.4.1.1.1).
const SIGNATURE: u8 = 0x01;
/// The decompressed length of a chunk (section 2.4.1.1.4).
const CHUNK: usize = 4096;
/// The three signature bits of a chunk header.
const CHUNK_SIGNATURE: u16 = 0b011;
/// The header's low twelve bits hold the chunk's length less these.
const SIZE_BIAS: usize = 3;
/// A copy is at least this long (section 2.4.1.3.19.1).
const SHORTEST_COPY: usize = 3;
/// The fewest bits of a copy token that hold the offset.
const FEWEST_OFFSET_BITS: u32 = 4;

/// Why a container cannot be read.
#[derive(Debug, PartialEq)]
pub(crate) enum Damage {
    Signature,
    Header,
    Truncated,
    /// A copy that starts before its chunk, or runs past its end.
    Copy,
    TooLarge,
}

impl Damage {
    pub fn why(&self) -> &'static str {
        match self {
            Self::Signature => "a compressed stream does not start as one",
            Self::Header => "a compressed chunk has a wrong header",
            Self::Truncated => "a compressed stream is cut short",
            Self::Copy => "a compressed chunk copies from outside itself",
            Self::TooLarge => "a compressed stream unpacks to too much",
        }
    }
}

/// How many bits of a copy token give the offset, when `within` bytes of the
/// chunk are already written.
fn offset_bits(within: usize) -> u32 {
    (usize::BITS - (within - 1).leading_zeros()).max(FEWEST_OFFSET_BITS)
}

fn chunk(data: &[u8], out: &mut Vec<u8>) -> Result<(), Damage> {
    let start = out.len();
    let mut at = 0;
    while at < data.len() {
        let flags = data[at];
        at += 1;
        for bit in 0..8 {
            if at >= data.len() {
                break;
            }
            if flags & (1 << bit) == 0 {
                out.push(data[at]);
                at += 1;
            } else {
                let token = data.get(at..at + 2).ok_or(Damage::Truncated)?;
                let token = usize::from(u16::from_le_bytes([token[0], token[1]]));
                at += 2;
                let within = out.len() - start;
                if within == 0 {
                    return Err(Damage::Copy);
                }
                let length_bits = 16 - offset_bits(within);
                let length = (token & ((1 << length_bits) - 1)) + SHORTEST_COPY;
                let offset = (token >> length_bits) + 1;
                if offset > within {
                    return Err(Damage::Copy);
                }
                // Byte by byte: a copy may run into what it writes.
                for _ in 0..length {
                    out.push(out[out.len() - offset]);
                }
            }
            if out.len() - start > CHUNK {
                return Err(Damage::Copy);
            }
        }
    }
    Ok(())
}

/// The bytes a compressed container holds, refused when they pass `most`.
pub(crate) fn decompress(data: &[u8], most: usize) -> Result<Vec<u8>, Damage> {
    let (&signature, mut rest) = data.split_first().ok_or(Damage::Signature)?;
    if signature != SIGNATURE {
        return Err(Damage::Signature);
    }
    let mut out = Vec::new();
    while !rest.is_empty() {
        let header = rest.get(..2).ok_or(Damage::Truncated)?;
        let header = u16::from_le_bytes([header[0], header[1]]);
        if (header >> 12) & 0b111 != CHUNK_SIGNATURE {
            return Err(Damage::Header);
        }
        let size = usize::from(header & 0x0FFF) + SIZE_BIAS;
        let compressed = header & 0x8000 != 0;
        // The last chunk may stop short of the size its header gives.
        let body = &rest[2..size.min(rest.len())];
        rest = &rest[size.min(rest.len())..];
        if compressed {
            chunk(body, &mut out)?;
        } else {
            out.extend_from_slice(body);
        }
        if out.len() > most {
            return Err(Damage::TooLarge);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        hex.split_whitespace()
            .map(|h| u8::from_str_radix(h, 16).unwrap())
            .collect()
    }

    /// [MS-OVBA] section 3.2.2, the normal compression example.
    #[test]
    fn decompresses_the_specifications_example() {
        let packed = bytes(
            "01 2F B0 00 23 61 61 61 62 63 64 65 82 66 00 70
             61 67 68 69 6A 01 38 08 61 6B 6C 00 20 6D 6E 6F
             70 06 71 02 70 04 00 72 73 74 75 76 10 77 78 79
             7A 00 2C",
        );
        let text = b"#aaabcdefaaaaghijaaaaaklaaamnopqaaaaaaaaaaaarstuvwxyzaaa";
        assert_eq!(decompress(&packed, 1 << 20).unwrap(), text);
    }

    #[test]
    fn decompression_never_panics() {
        let good = bytes("01 03 B0 02 61 45 00");
        assert_eq!(decompress(&good, 1 << 20).unwrap(), vec![b'a'; 73]);
        assert_eq!(decompress(&good, 72), Err(Damage::TooLarge));
        for length in 0..good.len() {
            let _ = decompress(&good[..length], 1 << 20);
        }
        for at in 0..good.len() {
            for byte in 0..=u8::MAX {
                let mut bad = good.clone();
                bad[at] = byte;
                let _ = decompress(&bad, 1 << 20);
            }
        }
        // A copy before the chunk's first byte.
        assert_eq!(
            decompress(&bytes("01 02 B0 01 00 00"), 1 << 20),
            Err(Damage::Copy)
        );
        // Arbitrary bytes, from a fixed generator.
        let mut seed = 1u32;
        for length in 0..600 {
            let mut noise = vec![0x01];
            for _ in 0..length {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                noise.push((seed >> 16) as u8);
            }
            let _ = decompress(&noise, 1 << 16);
        }
    }
}
