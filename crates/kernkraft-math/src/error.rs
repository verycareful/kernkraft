// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

use kernkraft_typeset::TypesetError;

#[derive(Debug, thiserror::Error)]
pub enum MathError {
    #[error("no font with a mathematics table can be read")]
    NoMathFont,
    #[error("the equation is nested more than {0} deep")]
    TooDeep(usize),
    #[error(transparent)]
    Text(#[from] TypesetError),
}
