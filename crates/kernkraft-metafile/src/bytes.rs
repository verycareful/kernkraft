// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Little-endian numbers at offsets in a record, checked against its end.

use crate::MetafileError;

#[derive(Clone, Copy)]
pub(crate) struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn len(self) -> usize {
        self.0.len()
    }

    pub fn slice(self, at: usize, length: usize) -> Result<&'a [u8], MetafileError> {
        at.checked_add(length)
            .and_then(|end| self.0.get(at..end))
            .ok_or(MetafileError::Truncated)
    }

    /// Everything from `at` on.
    pub fn from(self, at: usize) -> Result<Bytes<'a>, MetafileError> {
        self.0.get(at..).map(Bytes).ok_or(MetafileError::Truncated)
    }

    fn array<const N: usize>(self, at: usize) -> Result<[u8; N], MetafileError> {
        <[u8; N]>::try_from(self.slice(at, N)?).map_err(|_| MetafileError::Truncated)
    }

    pub fn u8(self, at: usize) -> Result<u8, MetafileError> {
        Ok(u8::from_le_bytes(self.array(at)?))
    }

    pub fn u16(self, at: usize) -> Result<u16, MetafileError> {
        Ok(u16::from_le_bytes(self.array(at)?))
    }

    pub fn i16(self, at: usize) -> Result<i16, MetafileError> {
        Ok(i16::from_le_bytes(self.array(at)?))
    }

    pub fn u32(self, at: usize) -> Result<u32, MetafileError> {
        Ok(u32::from_le_bytes(self.array(at)?))
    }

    pub fn i32(self, at: usize) -> Result<i32, MetafileError> {
        Ok(i32::from_le_bytes(self.array(at)?))
    }

    /// A 32-bit float, which must be a finite number.
    pub fn f32(self, at: usize) -> Result<f64, MetafileError> {
        let value = f32::from_le_bytes(self.array(at)?);
        if value.is_finite() {
            Ok(f64::from(value))
        } else {
            Err(MetafileError::BadGeometry)
        }
    }

    /// The number of items of `size` bytes each that the record says it holds
    /// from `at`, refused where they would pass its end.
    pub fn count(self, count: usize, at: usize, size: usize) -> Result<usize, MetafileError> {
        let length = count.checked_mul(size).ok_or(MetafileError::Truncated)?;
        self.slice(at, length)?;
        Ok(count)
    }

    /// UTF-16 code units.
    pub fn utf16(self, at: usize, units: usize) -> Result<Vec<u16>, MetafileError> {
        self.count(units, at, 2)?;
        (0..units).map(|i| self.u16(at + 2 * i)).collect()
    }
}
