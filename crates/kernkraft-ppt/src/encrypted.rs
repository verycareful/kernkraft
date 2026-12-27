// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! An encrypted presentation (MS-PPT section 2.3.7): every persist object of
//! the document stream and every field of the pictures stream is encrypted
//! with RC4 CryptoAPI, which is undone in place.

use kernkraft_opc::{Password, Rc4CryptoApi};

use crate::persist::Persist;
use crate::record::{kind, Header, HEADER_LEN};
use crate::PptError;

/// The block whose key every field of the pictures stream takes.
const PICTURE_BLOCK: u32 = 0;

/// The blip records and the entry that may hold one (MS-ODRAW sections 2.2.23
/// and 2.2.32).
const BLIPS: std::ops::RangeInclusive<u16> = 0xF018..=0xF117;
const METAFILES: [u16; 3] = [0xF01A, 0xF01B, 0xF01C];
const BSE: u16 = 0xF007;
/// The fields of a blip before its data.
const UID: usize = 16;
const METAFILE_HEADER: usize = 34;
const TAG: usize = 1;
/// The fields of a blip store entry before its name, and where the name's
/// length lies among them, counted back from their end.
const ENTRY_FIELDS: [usize; 11] = [1, 1, 16, 2, 4, 4, 4, 1, 1, 1, 1];
const NAME_LENGTH_BACK: usize = 3;

/// Decrypts both streams, whose encryption the session object describes.
///
/// The password is checked first: a wrong one is `WrongPassword`.
pub(crate) fn decrypt(
    persist: &Persist,
    session: u32,
    password: &Password,
    document: &mut [u8],
    pictures: &mut [u8],
) -> Result<(), PptError> {
    let cipher = {
        let held = persist.record(document, session, &[kind::CRYPT_SESSION])?;
        Rc4CryptoApi::open(held.data, password)?
    };
    let mut decrypted = 0;
    let whole = document.len();
    for (id, offset) in persist.objects().filter(|&(id, _)| id != session) {
        let at = offset as usize;
        let cut = || PptError::Malformed("an encrypted object is cut short");
        let mut head: [u8; HEADER_LEN] = document
            .get(at..)
            .and_then(<[u8]>::first_chunk)
            .copied()
            .ok_or_else(cut)?;
        cipher.apply(id, &mut head)?;
        let length = Header::read(head).length as usize;
        let object = length
            .checked_add(HEADER_LEN)
            .and_then(|whole| at.checked_add(whole))
            .and_then(|end| document.get_mut(at..end))
            .ok_or_else(cut)?;
        // Objects lie apart, so a file cannot make the same bytes be
        // decrypted over and over.
        decrypted += object.len();
        if decrypted > whole {
            return Err(PptError::Malformed("encrypted objects overlap"));
        }
        cipher.apply(id, object)?;
    }
    pictures_stream(&cipher, pictures)
}

/// Decrypts the next `length` bytes of `data` as one field, or what is left.
fn field(
    cipher: &Rc4CryptoApi,
    data: &mut [u8],
    at: &mut usize,
    length: usize,
) -> Result<(), PptError> {
    let end = at.saturating_add(length).min(data.len());
    cipher.apply(PICTURE_BLOCK, &mut data[*at..end])?;
    *at = end;
    Ok(())
}

/// The records of the pictures stream, one after the other.
fn pictures_stream(cipher: &Rc4CryptoApi, data: &mut [u8]) -> Result<(), PptError> {
    let mut at = 0;
    while let Some(header) = header(cipher, data, &mut at)? {
        // What the record's length takes in, cut to what there is.
        let end = at.saturating_add(header.length as usize).min(data.len());
        let held = &mut data[..end];
        match header.kind {
            BSE => entry(cipher, held, &mut at)?,
            kind if BLIPS.contains(&kind) => blip(cipher, held, &mut at, header)?,
            _ => {
                let rest = end - at;
                field(cipher, held, &mut at, rest)?;
            }
        }
        at = end;
    }
    Ok(())
}

/// Decrypts the header at `at` and passes it, none where too little is left.
fn header(
    cipher: &Rc4CryptoApi,
    data: &mut [u8],
    at: &mut usize,
) -> Result<Option<Header>, PptError> {
    let Some(bytes) = data.get_mut(*at..).and_then(<[u8]>::first_chunk_mut) else {
        return Ok(None);
    };
    cipher.apply(PICTURE_BLOCK, bytes)?;
    let header = Header::read(*bytes);
    *at += HEADER_LEN;
    Ok(Some(header))
}

/// The fields of a blip store entry: its own, its name, and the blip it may
/// hold.
fn entry(cipher: &Rc4CryptoApi, data: &mut [u8], at: &mut usize) -> Result<(), PptError> {
    for length in ENTRY_FIELDS {
        field(cipher, data, at, length)?;
    }
    let name = at
        .checked_sub(NAME_LENGTH_BACK)
        .and_then(|n| data.get(n))
        .map_or(0, |&n| usize::from(n));
    field(cipher, data, at, name)?;
    match header(cipher, data, at)? {
        Some(held) if BLIPS.contains(&held.kind) => blip(cipher, data, at, held),
        _ => Ok(()),
    }
}

/// The fields of a blip after its header: an identifier or two, a metafile's
/// header or a bitmap's tag, and the picture.
fn blip(
    cipher: &Rc4CryptoApi,
    data: &mut [u8],
    at: &mut usize,
    header: Header,
) -> Result<(), PptError> {
    // An odd instance names a blip with two identifiers.
    for _ in 0..=header.instance & 1 {
        field(cipher, data, at, UID)?;
    }
    let head = if METAFILES.contains(&header.kind) {
        METAFILE_HEADER
    } else {
        TAG
    };
    field(cipher, data, at, head)?;
    let rest = data.len() - *at;
    field(cipher, data, at, rest)
}
