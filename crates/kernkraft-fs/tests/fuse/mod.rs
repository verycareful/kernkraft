// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The smallest FUSE filesystem the tests need, speaking the kernel's
//! protocol (include/uapi/linux/fuse.h, protocol 7.31) on standard input,
//! which is an open `/dev/fuse` already mounted.
//!
//! It holds two folders, [`FROM`] and [`TO`], and two empty files in the
//! first. [`FREE`] can be renamed into the other folder; a rename of
//! [`STUCK`] is refused with EXDEV, as a server does whose folders are on
//! different filesystems below.

use std::io;

use rustix::io::Errno;

pub const FROM: &str = "from";
pub const TO: &str = "to";
pub const FREE: &str = "free";
pub const STUCK: &str = "stuck";

/// Node numbers. The root's is `FUSE_ROOT_ID`.
const ROOT: u64 = 1;
const FROM_NODE: u64 = 2;
const TO_NODE: u64 = 3;
const FREE_NODE: u64 = 4;
const STUCK_NODE: u64 = 5;

/// `enum fuse_opcode`, the requests answered here.
const LOOKUP: u32 = 1;
const FORGET: u32 = 2;
const GETATTR: u32 = 3;
/// A rename without flags; [`RENAME2`] is one with.
const RENAME: u32 = 12;
const INIT: u32 = 26;
const INTERRUPT: u32 = 36;
const BATCH_FORGET: u32 = 42;
const RENAME2: u32 = 45;

const PROTOCOL_MAJOR: u32 = 7;
const PROTOCOL_MINOR: u32 = 31;
/// `FUSE_MIN_READ_BUFFER`: a shorter read is refused with EINVAL.
const READ_BUFFER: usize = 8192;
/// The largest write the server takes; none is ever made.
const MAX_WRITE: u32 = 4096;
/// Sizes of `fuse_in_header`, `fuse_out_header`, `fuse_rename_in` and
/// `fuse_rename2_in`. The old name follows the last two.
const IN_HEADER: usize = 40;
const OUT_HEADER: usize = 16;
const RENAME_IN: usize = 8;
const RENAME2_IN: usize = 16;

const FOLDER_MODE: u32 = 0o040_755;
const FILE_MODE: u32 = 0o100_644;

/// Answers requests until the filesystem is unmounted (`ENODEV`).
pub fn serve() {
    let device = io::stdin();
    let mut buf = vec![0u8; READ_BUFFER];
    let mut free_is_in = FROM_NODE;
    loop {
        let n = match rustix::io::read(&device, &mut buf[..]) {
            Ok(n) => n,
            Err(Errno::INTR | Errno::NOENT) => continue,
            Err(Errno::NODEV) => return,
            Err(e) => panic!("reading /dev/fuse: {e}"),
        };
        let request = &buf[..n];
        let opcode = u32_at(request, 4);
        let node = u64_at(request, 16);
        let body = &request[IN_HEADER..];
        let answer = match opcode {
            FORGET | BATCH_FORGET | INTERRUPT => continue,
            INIT => Ok(init_out()),
            GETATTR => Ok(attr_out(node)),
            LOOKUP => lookup(node, until_nul(body), free_is_in).map(entry_out),
            RENAME | RENAME2 => {
                let to = u64_at(body, 0);
                let name_at = if opcode == RENAME {
                    RENAME_IN
                } else {
                    RENAME2_IN
                };
                match lookup(node, until_nul(&body[name_at..]), free_is_in) {
                    Ok(FREE_NODE) => {
                        free_is_in = to;
                        Ok(Vec::new())
                    }
                    Ok(_) => Err(Errno::XDEV),
                    Err(e) => Err(e),
                }
            }
            _ => Err(Errno::NOSYS),
        };
        let (error, payload) = match answer {
            Ok(payload) => (0, payload),
            Err(e) => (-e.raw_os_error(), Vec::new()),
        };
        // fuse_out_header, then the payload, in one write.
        let mut reply = Vec::with_capacity(OUT_HEADER + payload.len());
        reply.extend(((OUT_HEADER + payload.len()) as u32).to_ne_bytes());
        reply.extend(error.to_ne_bytes());
        reply.extend(u64_at(request, 8).to_ne_bytes());
        reply.extend(payload);
        rustix::io::write(&device, &reply).expect("writing /dev/fuse");
    }
}

fn lookup(parent: u64, name: &[u8], free_is_in: u64) -> Result<u64, Errno> {
    let is = |wanted: &str| name == wanted.as_bytes();
    match parent {
        ROOT if is(FROM) => Ok(FROM_NODE),
        ROOT if is(TO) => Ok(TO_NODE),
        FROM_NODE if is(STUCK) => Ok(STUCK_NODE),
        _ if parent == free_is_in && is(FREE) => Ok(FREE_NODE),
        _ => Err(Errno::NOENT),
    }
}

/// `struct fuse_init_out`: the version, and no optional feature.
fn init_out() -> Vec<u8> {
    const SIZE: usize = 64;
    let mut out = Vec::with_capacity(SIZE);
    let no_readahead = 0;
    let no_flags = 0;
    for field in [PROTOCOL_MAJOR, PROTOCOL_MINOR, no_readahead, no_flags] {
        out.extend(field.to_ne_bytes());
    }
    // max_background and congestion_threshold: the kernel's defaults.
    out.extend(0u32.to_ne_bytes());
    out.extend(MAX_WRITE.to_ne_bytes());
    out.resize(SIZE, 0);
    out
}

/// `struct fuse_attr`: an empty file or a folder of the user who serves it.
fn attr(node: u64) -> Vec<u8> {
    let mode = match node {
        FREE_NODE | STUCK_NODE => FILE_MODE,
        _ => FOLDER_MODE,
    };
    let links = 1;
    let mut out = Vec::new();
    // ino, then size, blocks, atime, mtime, ctime.
    out.extend(node.to_ne_bytes());
    out.extend([0u8; 5 * 8]);
    // atimensec, mtimensec, ctimensec.
    out.extend([0u8; 3 * 4]);
    for field in [
        mode,
        links,
        rustix::process::geteuid().as_raw(),
        rustix::process::getegid().as_raw(),
    ] {
        out.extend(field.to_ne_bytes());
    }
    // rdev, blksize, flags.
    out.extend([0u8; 3 * 4]);
    out
}

/// `struct fuse_attr_out`, valid for no time: the kernel asks again.
fn attr_out(node: u64) -> Vec<u8> {
    let mut out = vec![0u8; 8 + 2 * 4];
    out.extend(attr(node));
    out
}

/// `struct fuse_entry_out`, name and attributes valid for no time.
fn entry_out(node: u64) -> Vec<u8> {
    let mut out = node.to_ne_bytes().to_vec();
    // generation, entry_valid, attr_valid and the two nanosecond fields.
    out.extend([0u8; 3 * 8 + 2 * 4]);
    out.extend(attr(node));
    out
}

fn until_nul(bytes: &[u8]) -> &[u8] {
    bytes.split(|&b| b == 0).next().unwrap()
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_ne_bytes(bytes[at..at + 8].try_into().unwrap())
}
