// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Writing a compound file as version 4, with 4096-byte sectors, the form
//! Office writes its password-protected documents in. The layout is the FAT,
//! the DIFAT, the directory, the mini FAT, the mini stream and then each long
//! stream, every one in one run of sectors.

use crate::OpcError;

use super::*;

/// Version 4 (MS-CFB section 2.2).
const VERSION: u16 = 4;

/// Writes a compound file whose root storage holds `items`.
pub fn write(items: &[Item]) -> Result<Vec<u8>, OpcError> {
    write_as(items, VERSION, [0; CLASS_LEN])
}

/// `file` written again with the stream `name` of its root storage holding
/// `data`. Every other stream and storage, the root's class and the version
/// are kept, as the object that reads the file expects.
pub fn replace(file: &CompoundFile, name: &str, data: Vec<u8>) -> Result<Vec<u8>, OpcError> {
    let mut items = file.items()?;
    let held = items
        .iter_mut()
        .find_map(|item| match item {
            Item::Stream { name: found, data } if sibling_order(found, name).is_eq() => Some(data),
            _ => None,
        })
        .ok_or_else(|| invalid("no stream of that name"))?;
    *held = data;
    write_as(&items, file.version(), file.root_class())
}

/// One directory entry to be written.
struct Node<'a> {
    name: &'a str,
    kind: u8,
    data: &'a [u8],
    left: u32,
    right: u32,
    child: u32,
    meta: [u8; STORAGE_META_LEN],
    colour: u8,
}

fn invalid(why: &'static str) -> OpcError {
    OpcError::InvalidEdit { why }
}

fn check_name(name: &str) -> Result<(), OpcError> {
    let units = name.encode_utf16().count();
    if units == 0 || units > MAX_NAME || name.contains(BARRED) {
        return Err(invalid("not a name a compound file can hold"));
    }
    Ok(())
}

/// Appends `items` and all below them to `nodes`, and gives the id of the root
/// of their sibling tree.
fn lay_out<'a>(nodes: &mut Vec<Node<'a>>, items: &'a [Item]) -> Result<u32, OpcError> {
    let mut sorted: Vec<&Item> = items.iter().collect();
    for item in &sorted {
        check_name(item.name())?;
    }
    sorted.sort_by(|a, b| sibling_order(a.name(), b.name()));
    if sorted
        .windows(2)
        .any(|w| sibling_order(w[0].name(), w[1].name()).is_eq())
    {
        return Err(invalid("two entries of one storage have one name"));
    }
    let first = nodes.len();
    for item in &sorted {
        let (kind, data, meta) = match item {
            Item::Stream { data, .. } => (STREAM, data.as_slice(), [0; STORAGE_META_LEN]),
            Item::Storage { meta, .. } => (STORAGE, [].as_slice(), *meta),
        };
        nodes.push(Node {
            name: item.name(),
            kind,
            data,
            left: NO_STREAM,
            right: NO_STREAM,
            child: NO_STREAM,
            colour: BLACK,
            meta,
        });
    }
    // A tree split at its middle is full on every level but the last, so
    // making the last level red and the rest black is a red-black tree.
    let deepest = usize::BITS - sorted.len().leading_zeros();
    let top = balance(nodes, first, sorted.len(), 1, deepest);
    for (offset, item) in sorted.iter().enumerate() {
        if let Item::Storage { items, .. } = item {
            let child = lay_out(nodes, items)?;
            nodes[first + offset].child = child;
        }
    }
    Ok(top)
}

fn balance(nodes: &mut [Node<'_>], first: usize, len: usize, depth: u32, deepest: u32) -> u32 {
    if len == 0 {
        return NO_STREAM;
    }
    let middle = len / 2;
    let left = balance(nodes, first, middle, depth + 1, deepest);
    let right = balance(
        nodes,
        first + middle + 1,
        len - middle - 1,
        depth + 1,
        deepest,
    );
    let at = first + middle;
    nodes[at].left = left;
    nodes[at].right = right;
    if depth == deepest && depth > 1 {
        nodes[at].colour = RED;
    }
    // Entry ids are bounded by the sectors of the file, far below u32::MAX.
    at as u32
}

fn put(out: &mut [u8], at: usize, bytes: &[u8]) {
    out[at..at + bytes.len()].copy_from_slice(bytes);
}

/// The FAT and the run of sectors each part of the file is given. The range
/// lock sector (section 2.8) is passed over.
struct Allocation {
    fat: Vec<u32>,
    lock: usize,
}

impl Allocation {
    /// The next free sector, which is left marked as the end of a chain.
    fn take(&mut self) -> usize {
        if self.fat.len() == self.lock {
            self.fat.push(END_OF_CHAIN);
        }
        self.fat.push(END_OF_CHAIN);
        self.fat.len() - 1
    }

    /// `count` sectors chained together.
    fn run(&mut self, count: usize) -> Vec<usize> {
        let held: Vec<usize> = (0..count).map(|_| self.take()).collect();
        for pair in held.windows(2) {
            self.fat[pair[0]] = pair[1] as u32;
        }
        held
    }
}

/// The FAT and DIFAT sectors a file of `others` sectors needs, the range lock
/// sector counted where the file reaches it.
fn tables(others: usize, per_sector: usize, lock: usize) -> (usize, usize) {
    let (mut fat, mut difat) = (0, 0);
    loop {
        let mut total = others + fat + difat;
        if total > lock {
            total += 1;
        }
        let want_fat = total.div_ceil(per_sector);
        let want_difat = want_fat
            .saturating_sub(HEADER_DIFAT)
            .div_ceil(per_sector - 1);
        if (want_fat, want_difat) == (fat, difat) {
            return (fat, difat);
        }
        (fat, difat) = (want_fat, want_difat);
    }
}

fn write_as(items: &[Item], version: u16, class: [u8; CLASS_LEN]) -> Result<Vec<u8>, OpcError> {
    let shift = VERSIONS
        .iter()
        .find(|v| v.0 == version)
        .map(|v| v.1)
        .ok_or_else(|| invalid("not a version of compound file"))?;
    let sector = 1usize << shift;
    let mut nodes = vec![Node {
        name: ROOT_NAME,
        kind: ROOT,
        data: &[],
        left: NO_STREAM,
        right: NO_STREAM,
        child: NO_STREAM,
        colour: BLACK,
        meta: [0; STORAGE_META_LEN],
    }];
    let child = lay_out(&mut nodes, items)?;
    nodes[0].child = child;

    let mut mini_stream = Vec::new();
    let mut mini_fat: Vec<u32> = Vec::new();
    // Where each stream starts.
    let mut starts = vec![0u32; nodes.len()];
    for (id, node) in nodes.iter().enumerate() {
        if node.kind == STREAM && node.data.is_empty() {
            starts[id] = END_OF_CHAIN;
        } else if node.kind == STREAM && (node.data.len() as u64) < CUTOFF {
            starts[id] = mini_fat.len() as u32;
            let count = node.data.len().div_ceil(MINI_SECTOR);
            for _ in 1..count {
                mini_fat.push((mini_fat.len() + 1) as u32);
            }
            mini_fat.push(END_OF_CHAIN);
            mini_stream.extend_from_slice(node.data);
            mini_stream.resize(mini_fat.len() * MINI_SECTOR, 0);
        }
    }

    let long = |node: &Node<'_>| node.kind == STREAM && node.data.len() as u64 >= CUTOFF;
    let per_sector = sector / 4;
    let directory_count = nodes.len().div_ceil(sector / ENTRY_LEN);
    let mini_fat_count = mini_fat.len().div_ceil(per_sector);
    let mini_count = mini_stream.len().div_ceil(sector);
    let long_count: usize = nodes
        .iter()
        .filter(|n| long(n))
        .map(|n| n.data.len().div_ceil(sector))
        .sum();
    let others = directory_count + mini_fat_count + mini_count + long_count;
    let lock = (RANGE_LOCK_OFFSET / sector as u64) as usize - 1;
    let (fat_count, difat_count) = tables(others, per_sector, lock);
    let total = others + fat_count + difat_count;
    if total as u64 >= u64::from(MAX_SECTOR) {
        return Err(OpcError::TooLarge {
            what: "compound file",
        });
    }

    let mut allocation = Allocation {
        fat: Vec::with_capacity(fat_count * per_sector),
        lock,
    };
    let fat_sectors: Vec<usize> = (0..fat_count).map(|_| allocation.take()).collect();
    for &s in &fat_sectors {
        allocation.fat[s] = FAT_MARK;
    }
    let difat_sectors: Vec<usize> = (0..difat_count).map(|_| allocation.take()).collect();
    for &s in &difat_sectors {
        allocation.fat[s] = DIFAT_MARK;
    }
    let directory = allocation.run(directory_count);
    let mini_fat_sectors = allocation.run(mini_fat_count);
    let mini_sectors = allocation.run(mini_count);
    let long_sectors: Vec<(usize, Vec<usize>)> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| long(n))
        .map(|(id, n)| (id, allocation.run(n.data.len().div_ceil(sector))))
        .collect();
    for (id, held) in &long_sectors {
        starts[*id] = held.first().map_or(END_OF_CHAIN, |&s| s as u32);
    }
    let first = |held: &[usize]| held.first().map_or(END_OF_CHAIN, |&s| s as u32);
    starts[0] = first(&mini_sectors);

    let mut fat = allocation.fat;
    let sectors = fat.len();
    fat.resize(fat_count * per_sector, FREE);

    let mut out = vec![0u8; (sectors + 1) * sector];
    put(&mut out, 0, &SIGNATURE);
    put(&mut out, MINOR_VERSION, &MINOR.to_le_bytes());
    put(&mut out, MAJOR_VERSION, &version.to_le_bytes());
    put(&mut out, BYTE_ORDER, &LITTLE_ENDIAN.to_le_bytes());
    put(&mut out, SECTOR_SHIFT, &shift.to_le_bytes());
    put(&mut out, MINI_SHIFT, &MINI_SHIFT_VALUE.to_le_bytes());
    // Version 3 keeps no count of directory sectors.
    let counted = if version == 3 { 0 } else { directory_count };
    put(&mut out, DIRECTORY_SECTORS, &(counted as u32).to_le_bytes());
    put(&mut out, FAT_SECTORS, &(fat_count as u32).to_le_bytes());
    put(&mut out, FIRST_DIRECTORY, &first(&directory).to_le_bytes());
    put(&mut out, CUTOFF_FIELD, &(CUTOFF as u32).to_le_bytes());
    put(
        &mut out,
        FIRST_MINIFAT,
        &first(&mini_fat_sectors).to_le_bytes(),
    );
    put(
        &mut out,
        MINIFAT_SECTORS,
        &(mini_fat_count as u32).to_le_bytes(),
    );
    put(&mut out, FIRST_DIFAT, &first(&difat_sectors).to_le_bytes());
    put(&mut out, DIFAT_SECTORS, &(difat_count as u32).to_le_bytes());
    for i in 0..HEADER_DIFAT {
        let location = fat_sectors.get(i).map_or(FREE, |&s| s as u32);
        put(&mut out, DIFAT + i * 4, &location.to_le_bytes());
    }

    let at = |number: usize| (number + 1) * sector;
    for (table, held) in fat.chunks(per_sector).zip(&fat_sectors) {
        for (i, value) in table.iter().enumerate() {
            put(&mut out, at(*held) + i * 4, &value.to_le_bytes());
        }
    }
    // The FAT sector numbers past the header's, and each DIFAT sector's link.
    let rest = fat_sectors.get(HEADER_DIFAT..).unwrap_or_default();
    for (index, held) in difat_sectors.iter().enumerate() {
        let entries = per_sector - 1;
        for i in 0..entries {
            let location = rest.get(index * entries + i).map_or(FREE, |&s| s as u32);
            put(&mut out, at(*held) + i * 4, &location.to_le_bytes());
        }
        let next = difat_sectors
            .get(index + 1)
            .map_or(END_OF_CHAIN, |&s| s as u32);
        put(&mut out, at(*held) + entries * 4, &next.to_le_bytes());
    }

    let per_directory = sector / ENTRY_LEN;
    for (slot, held) in directory.iter().enumerate() {
        for i in 0..per_directory {
            let start = at(*held) + i * ENTRY_LEN;
            let id = slot * per_directory + i;
            let Some(node) = nodes.get(id) else {
                for field in [LEFT, RIGHT, CHILD] {
                    put(&mut out, start + field, &NO_STREAM.to_le_bytes());
                }
                continue;
            };
            let name: Vec<u8> = node
                .name
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect();
            put(&mut out, start, &name);
            put(
                &mut out,
                start + NAME_LENGTH,
                &((name.len() + 2) as u16).to_le_bytes(),
            );
            put(&mut out, start + OBJECT_TYPE, &[node.kind]);
            put(&mut out, start + COLOR, &[node.colour]);
            if node.kind == STORAGE {
                put(&mut out, start + CLASS, &node.meta);
            }
            if node.kind == ROOT {
                put(&mut out, start + CLASS, &class);
            }
            put(&mut out, start + LEFT, &node.left.to_le_bytes());
            put(&mut out, start + RIGHT, &node.right.to_le_bytes());
            put(&mut out, start + CHILD, &node.child.to_le_bytes());
            put(&mut out, start + START, &starts[id].to_le_bytes());
            let size = if node.kind == ROOT {
                mini_stream.len() as u64
            } else {
                node.data.len() as u64
            };
            put(&mut out, start + SIZE, &size.to_le_bytes());
        }
    }

    for (table, held) in mini_fat.chunks(per_sector).zip(&mini_fat_sectors) {
        for i in 0..per_sector {
            let value = table.get(i).copied().unwrap_or(FREE);
            put(&mut out, at(*held) + i * 4, &value.to_le_bytes());
        }
    }
    let mut fill = |data: &[u8], held: &[usize]| {
        for (chunk, &number) in data.chunks(sector).zip(held) {
            put(&mut out, at(number), chunk);
        }
    };
    fill(&mini_stream, &mini_sectors);
    for (id, held) in &long_sectors {
        fill(nodes[*id].data, held);
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::cfb::CompoundFile;
    use crate::Limits;

    /// A stream large enough that the header cannot name every FAT sector
    /// (MS-CFB section 2.5), written with 512-byte sectors to keep it small.
    #[test]
    fn a_file_with_a_difat_chain_reads_back() {
        // 109 FAT sectors of 128 entries describe 13952 sectors of 512 bytes.
        let len = 130 * 128 * 512;
        let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let items = [Item::Stream {
            name: "big".to_owned(),
            data: data.clone(),
        }];
        let bytes = write_as(&items, 3, [0; CLASS_LEN]).unwrap();
        let difat = u32::from_le_bytes(bytes[DIFAT_SECTORS..DIFAT_SECTORS + 4].try_into().unwrap());
        assert!(difat > 0);
        let file = CompoundFile::read(bytes, &Limits::default()).unwrap();
        assert_eq!(file.stream(&["big"]).unwrap(), Some(data));
    }

    /// MS-CFB section 2.8: the sector over the range lock holds nothing and
    /// ends no chain but its own.
    #[test]
    fn the_range_lock_sector_is_passed_over() {
        let mut allocation = Allocation {
            fat: Vec::new(),
            lock: 2,
        };
        assert_eq!(allocation.run(4), [0, 1, 3, 4]);
        assert_eq!(allocation.fat, [1, 3, END_OF_CHAIN, 4, END_OF_CHAIN]);
        let (fat, difat) = tables(3, 128, 2);
        assert_eq!((fat, difat), (1, 0));
    }
}
