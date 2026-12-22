// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Factor, ported from CodeMirror's `factor.js` (a simple mode).

use std::sync::OnceLock;

use super::simple::{Rule, SimpleMode};

const K: Option<&str> = Some("keyword");
const S: Option<&str> = Some("string");

pub(crate) static FACTOR: SimpleMode = SimpleMode {
    states: &[
        (
            "start",
            &[
                Rule::new(r"#?!.*", &[Some("comment")]),
                Rule::new(r#"""""#, &[S]).next("string3"),
                Rule::new(r"(STRING:)(\s)", &[K, None]).next("string2"),
                Rule::new(r#"\S*?""#, &[S]).next("string"),
                Rule::new(
                    r"(?:0x[\d,a-f]+)|(?:0o[0-7]+)|(?:0b[0,1]+)|(?:\-?\d+.?\d*)(?=\s)",
                    &[Some("number")],
                ),
                Rule::new(
                    r"((?:GENERIC)|\:?\:)(\s+)(\S+)(\s+)(\()",
                    &[K, None, Some("def"), None, Some("bracket")],
                )
                .next("stack"),
                Rule::new(
                    r"(M\:)(\s+)(\S+)(\s+)(\S+)",
                    &[K, None, Some("def"), None, Some("tag")],
                ),
                Rule::new(r"USING\:", &[K]).next("vocabulary"),
                Rule::new(r"(USE\:|IN\:)(\s+)(\S+)(?=\s|$)", &[K, None, Some("tag")]),
                Rule::new(r"(\S+\:)(\s+)(\S+)(?=\s|$)", &[K, None, Some("def")]),
                Rule::new(
                    r"(?:;|\\|t|f|if|loop|while|until|do|PRIVATE>|<PRIVATE|\.|\S*\[|\]|\S*\{|\})(?=\s|$)",
                    &[K],
                ),
                Rule::new(r"\S+[\)>\.\*\?]+(?=\s|$)", &[Some("builtin")]),
                Rule::new(r"[\)><]+\S+(?=\s|$)", &[Some("builtin")]),
                Rule::new(r"(?:[\+\-\=/\*<>])(?=\s|$)", &[K]),
                Rule::new(r"\S+", &[Some("variable")]),
                Rule::new(r"\s+|.", &[None]),
            ],
        ),
        (
            "vocabulary",
            &[
                Rule::new(r";", &[K]).next("start"),
                Rule::new(r"\S+", &[Some("tag")]),
                Rule::new(r"\s+|.", &[None]),
            ],
        ),
        (
            "string",
            &[
                Rule::new(r#"(?:[^\\]|\\.)*?""#, &[S]).next("start"),
                Rule::new(r".*", &[S]),
            ],
        ),
        (
            "string2",
            &[Rule::new(r";", &[K]).next("start"), Rule::new(r".*", &[S])],
        ),
        (
            "string3",
            &[
                Rule::new(r#"(?:[^\\]|\\.)*?""""#, &[S]).next("start"),
                Rule::new(r".*", &[S]),
            ],
        ),
        (
            "stack",
            &[
                Rule::new(r"\)", &[Some("bracket")]).next("start"),
                Rule::new(r"--", &[Some("bracket")]),
                Rule::new(r"\S+", &[Some("meta")]),
                Rule::new(r"\s+|.", &[None]),
            ],
        ),
    ],
    compiled: OnceLock::new(),
};
