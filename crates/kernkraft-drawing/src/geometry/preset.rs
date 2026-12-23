// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The preset shapes by name.

use super::definition::Definition;
use super::preset_data::PRESETS;

pub(super) fn definition(name: &str) -> Option<&'static Definition> {
    PRESETS
        .binary_search_by_key(&name, |(n, _)| n)
        .ok()
        .map(|i| &PRESETS[i].1)
}

/// The names of every preset shape (`ST_ShapeType`).
pub fn preset_names() -> impl Iterator<Item = &'static str> {
    PRESETS.iter().map(|(name, _)| *name)
}
