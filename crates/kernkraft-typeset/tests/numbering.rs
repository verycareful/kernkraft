// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The labels of every numbering scheme. The forms are those PowerPoint's
//! PDF export shows for 1 to 4; past the last letter of an alphabet and past
//! the other limits they are those ECMA-376-1 17.18.59 and 20.1.10.61 give.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use kernkraft_typeset::number::NumberScheme;

const NUMBERS: [u32; 7] = [1, 2, 9, 10, 26, 27, 100];

#[test]
fn every_scheme_numbers_as_specified() {
    #[rustfmt::skip]
    let table: [(&str, [&str; 7]); 41] = [
        ("alphaLcParenBoth", ["(a)", "(b)", "(i)", "(j)", "(z)", "(aa)", "(vvvv)"]),
        ("alphaUcParenBoth", ["(A)", "(B)", "(I)", "(J)", "(Z)", "(AA)", "(VVVV)"]),
        ("alphaLcParenR", ["a)", "b)", "i)", "j)", "z)", "aa)", "vvvv)"]),
        ("alphaUcParenR", ["A)", "B)", "I)", "J)", "Z)", "AA)", "VVVV)"]),
        ("alphaLcPeriod", ["a.", "b.", "i.", "j.", "z.", "aa.", "vvvv."]),
        ("alphaUcPeriod", ["A.", "B.", "I.", "J.", "Z.", "AA.", "VVVV."]),
        ("arabicParenBoth", ["(1)", "(2)", "(9)", "(10)", "(26)", "(27)", "(100)"]),
        ("arabicParenR", ["1)", "2)", "9)", "10)", "26)", "27)", "100)"]),
        ("arabicPeriod", ["1.", "2.", "9.", "10.", "26.", "27.", "100."]),
        ("arabicPlain", ["1", "2", "9", "10", "26", "27", "100"]),
        ("romanLcParenBoth", ["(i)", "(ii)", "(ix)", "(x)", "(xxvi)", "(xxvii)", "(c)"]),
        ("romanUcParenBoth", ["(I)", "(II)", "(IX)", "(X)", "(XXVI)", "(XXVII)", "(C)"]),
        ("romanLcParenR", ["i)", "ii)", "ix)", "x)", "xxvi)", "xxvii)", "c)"]),
        ("romanUcParenR", ["I)", "II)", "IX)", "X)", "XXVI)", "XXVII)", "C)"]),
        ("romanLcPeriod", ["i.", "ii.", "ix.", "x.", "xxvi.", "xxvii.", "c."]),
        ("romanUcPeriod", ["I.", "II.", "IX.", "X.", "XXVI.", "XXVII.", "C."]),
        ("circleNumDbPlain", ["①", "②", "⑨", "⑩", "26", "27", "100"]),
        ("circleNumWdBlackPlain", ["❶", "❷", "❾", "❿", "26", "27", "100"]),
        ("circleNumWdWhitePlain", ["①", "②", "⑨", "⑩", "26", "27", "100"]),
        ("arabicDbPeriod", ["１．", "２．", "９．", "１０．", "２６．", "２７．", "１００．"]),
        ("arabicDbPlain", ["１", "２", "９", "１０", "２６", "２７", "１００"]),
        ("ea1ChsPeriod", ["一.", "二.", "九.", "十.", "二十六.", "二十七.", "一〇〇."]),
        ("ea1ChsPlain", ["一", "二", "九", "十", "二十六", "二十七", "一〇〇"]),
        ("ea1ChtPeriod", ["一.", "二.", "九.", "十.", "二六.", "二七.", "一〇〇."]),
        ("ea1ChtPlain", ["一", "二", "九", "十", "二六", "二七", "一〇〇"]),
        ("ea1JpnChsDbPeriod", ["一．", "二．", "九．", "一〇．", "二六．", "二七．", "一〇〇．"]),
        ("ea1JpnKorPlain", ["一", "二", "九", "一〇", "二六", "二七", "一〇〇"]),
        ("ea1JpnKorPeriod", ["一.", "二.", "九.", "一〇.", "二六.", "二七.", "一〇〇."]),
        // 28 letters: 100 is the 16th, written four times.
        ("arabic1Minus", ["أ-", "ب-", "ذ-", "ر-", "ه-", "و-", "طططط-"]),
        ("arabic2Minus", ["أ-", "ب-", "ط-", "ي-", "ض-", "غ-", "عععع-"]),
        // 22 letters, then the last one after the letter for each time round.
        ("hebrew2Minus", ["א-", "ב-", "ט-", "י-", "דת-", "הת-", "לתתתת-"]),
        ("thaiAlphaPeriod", ["ก.", "ข.", "ฌ.", "ญ.", "ฝ.", "พ.", "ตตต."]),
        ("thaiAlphaParenR", ["ก)", "ข)", "ฌ)", "ญ)", "ฝ)", "พ)", "ตตต)"]),
        ("thaiAlphaParenBoth", ["(ก)", "(ข)", "(ฌ)", "(ญ)", "(ฝ)", "(พ)", "(ตตต)"]),
        ("thaiNumPeriod", ["๑.", "๒.", "๙.", "๑๐.", "๒๖.", "๒๗.", "๑๐๐."]),
        ("thaiNumParenR", ["๑)", "๒)", "๙)", "๑๐)", "๒๖)", "๒๗)", "๑๐๐)"]),
        ("thaiNumParenBoth", ["(๑)", "(๒)", "(๙)", "(๑๐)", "(๒๖)", "(๒๗)", "(๑๐๐)"]),
        // 18 vowels.
        ("hindiAlphaPeriod", ["अ.", "आ.", "ऍ.", "ऎ.", "ऌऌ.", "ऍऍ.", "ऎऎऎऎऎऎ."]),
        ("hindiNumPeriod", ["१.", "२.", "९.", "१०.", "२६.", "२७.", "१००."]),
        ("hindiNumParenR", ["१)", "२)", "९)", "१०)", "२६)", "२७)", "१००)"]),
        // 37 consonants.
        ("hindiAlpha1Period", ["क.", "ख.", "झ.", "ञ.", "म.", "य.", "ममम."]),
    ];
    assert_eq!(table.len(), NumberScheme::ALL.len());
    for (name, expected) in table {
        let scheme = NumberScheme::from_name(name).unwrap();
        assert_eq!(scheme.name(), name);
        let labels: Vec<String> = NUMBERS.iter().map(|&n| scheme.label(n)).collect();
        assert_eq!(labels, expected, "{name}");
    }
}
