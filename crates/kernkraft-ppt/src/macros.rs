// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The macro project: a compound file kept in an OLE storage record, plain or
//! compressed (MS-PPT sections 2.10.34 to 2.10.36 and 2.10.40).

use std::io::Read;

use kernkraft_opc::{Limits, OpcError};

use crate::record::Record;
use crate::PptError;

/// The record instance of a compressed storage.
const COMPRESSED: u16 = 1;

/// The compound file a storage record holds, its bytes untouched.
pub(crate) fn project(record: &Record, limits: &Limits) -> Result<Vec<u8>, PptError> {
    if record.instance != COMPRESSED {
        return Ok(record.data.to_vec());
    }
    let stated = u64::from(record.u32(0)?);
    // The ratio a package's parts are held to holds here too.
    let most = limits
        .max_total
        .min((record.data.len() as u64).saturating_mul(u64::from(limits.max_ratio)));
    if stated > most {
        return Err(PptError::Container(OpcError::TooLarge {
            what: "macro project size",
        }));
    }
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(record.data.get(4..).unwrap_or_default())
        .take(stated + 1)
        .read_to_end(&mut out)
        .map_err(|_| PptError::Malformed("the macro project does not unpack"))?;
    if out.len() as u64 != stated {
        return Err(PptError::Malformed(
            "the macro project is not of the size stated",
        ));
    }
    Ok(out)
}
