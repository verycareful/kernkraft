// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The constants of the VBA library (MS-VBAL section 6.1.1).

use crate::coerce::Env;
use crate::value::Value;

/// The colours `QBColor` numbers.
pub(super) const QUICKBASIC_COLOURS: [i32; 16] = [
    0x000000, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xC0C0C0, 0x808080,
    0xFF0000, 0x00FF00, 0xFFFF00, 0x0000FF, 0xFF00FF, 0x00FFFF, 0xFFFFFF,
];

/// `vbObjectError`, the start of a class's own error numbers.
const OBJECT_ERROR: i32 = -2_147_221_504;

const NUMBERS: &[(&str, i32)] = &[
    ("vbobjecterror", OBJECT_ERROR),
    ("vbbinarycompare", 0),
    ("vbtextcompare", 1),
    ("vbdatabasecompare", 2),
    ("vbusesystem", 0),
    ("vbusesystemdayofweek", 0),
    ("vbsunday", 1),
    ("vbmonday", 2),
    ("vbtuesday", 3),
    ("vbwednesday", 4),
    ("vbthursday", 5),
    ("vbfriday", 6),
    ("vbsaturday", 7),
    ("vbfirstjan1", 1),
    ("vbfirstfourdays", 2),
    ("vbfirstfullweek", 3),
    ("vbokonly", 0),
    ("vbokcancel", 1),
    ("vbabortretryignore", 2),
    ("vbyesnocancel", 3),
    ("vbyesno", 4),
    ("vbretrycancel", 5),
    ("vbcritical", 16),
    ("vbquestion", 32),
    ("vbexclamation", 48),
    ("vbinformation", 64),
    ("vbdefaultbutton1", 0),
    ("vbdefaultbutton2", 256),
    ("vbdefaultbutton3", 512),
    ("vbdefaultbutton4", 768),
    ("vbapplicationmodal", 0),
    ("vbsystemmodal", 4096),
    ("vbmsgboxhelpbutton", 16384),
    ("vbmsgboxsetforeground", 65536),
    ("vbmsgboxright", 524_288),
    ("vbmsgboxrtlreading", 1_048_576),
    ("vbok", 1),
    ("vbcancel", 2),
    ("vbabort", 3),
    ("vbretry", 4),
    ("vbignore", 5),
    ("vbyes", 6),
    ("vbno", 7),
    ("vbempty", 0),
    ("vbnull", 1),
    ("vbinteger", 2),
    ("vblong", 3),
    ("vbsingle", 4),
    ("vbdouble", 5),
    ("vbcurrency", 6),
    ("vbdate", 7),
    ("vbstring", 8),
    ("vbobject", 9),
    ("vberror", 10),
    ("vbboolean", 11),
    ("vbvariant", 12),
    ("vbdataobject", 13),
    ("vbdecimal", 14),
    ("vbbyte", 17),
    ("vblonglong", 20),
    ("vbuserdefinedtype", 36),
    ("vbarray", 8192),
    ("vbblack", 0x000000),
    ("vbred", 0x0000FF),
    ("vbgreen", 0x00FF00),
    ("vbyellow", 0x00FFFF),
    ("vbblue", 0xFF0000),
    ("vbmagenta", 0xFF00FF),
    ("vbcyan", 0xFFFF00),
    ("vbwhite", 0xFFFFFF),
    ("vbuppercase", 1),
    ("vblowercase", 2),
    ("vbpropercase", 3),
    ("vbunicode", 64),
    ("vbfromunicode", 128),
    ("vbgeneraldate", 0),
    ("vblongdate", 1),
    ("vbshortdate", 2),
    ("vblongtime", 3),
    ("vbshorttime", 4),
    ("vbusedefault", -2),
    ("vbtrue", -1),
    ("vbfalse", 0),
];

const STRINGS: &[(&str, &str)] = &[
    ("vbcr", "\r"),
    ("vblf", "\n"),
    ("vbcrlf", "\r\n"),
    // `Chr(13) & Chr(10)` on Windows, which this stands in for.
    ("vbnewline", "\r\n"),
    ("vbtab", "\t"),
    ("vbback", "\u{8}"),
    ("vbformfeed", "\u{c}"),
    ("vbverticaltab", "\u{b}"),
    ("vbnullchar", "\0"),
    ("vbnullstring", ""),
];

pub(super) fn value(key: &str, env: &Env) -> Option<Value> {
    if !key.starts_with("vb") {
        return None;
    }
    NUMBERS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|&(_, n)| Value::Long(n))
        .or_else(|| {
            STRINGS
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, s)| env.text(s))
        })
}
