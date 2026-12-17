// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The faces the crate carries for `Symbol` and `ZapfDingbats` (ISO
//! 32000-1:2008, 9.6.2.2; Annex D.5 and D.6), so that either font is drawn
//! whole when it is not embedded and the application's list has no face of
//! its families. They are URW's, as bare CFF programs, under the SIL Open
//! Font License 1.1: see `NOTICE`.

use crate::font::Font;

/// A face carried by the crate.
pub(super) struct Shipped {
    /// The family it is reported under.
    pub family: &'static str,
    /// The font program.
    pub data: &'static [u8],
}

const SYMBOL: Shipped = Shipped {
    family: "Standard Symbols PS",
    data: include_bytes!("../../assets/StandardSymbolsPS.cff"),
};
const DINGBATS: Shipped = Shipped {
    family: "Dingbats",
    data: include_bytes!("../../assets/Dingbats.cff"),
};

/// The face for `font`, when it is one of the two standard symbol fonts.
pub(super) fn face_for(font: &Font) -> Option<Shipped> {
    match font.standard()?.name {
        "Symbol" => Some(SYMBOL),
        "ZapfDingbats" => Some(DINGBATS),
        _ => None,
    }
}
