// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Every example of the CommonMark 0.31.2 specification, run through the
//! parser and the writer and compared with the HTML the specification gives.
//!
//! The specification files are kept unchanged in `tests/spec/` (see
//! `NOTICE`). An example the parser does not reach yet is listed in
//! [`PENDING`]: the test fails when a listed example passes, so the list
//! only shrinks, and when an unlisted one fails.

use std::collections::BTreeSet;

use super::{parse, Extensions};
use crate::write::{write_html, WriteOptions};

const COMMONMARK: &str = include_str!("../../tests/spec/commonmark-0.31.2-spec.txt");
const GFM: &str = include_str!("../../tests/spec/gfm-0.29-spec.txt");

/// Examples (by their number in the specification) that need a construct
/// the parser does not have yet: none.
const PENDING: &[u32] = &[];

/// One example of a specification file.
#[derive(Debug)]
pub(crate) struct Example {
    pub number: u32,
    pub section: String,
    /// The word after `example` on the opening line (`table`, `autolink`),
    /// empty for CommonMark's own examples.
    pub extension: String,
    pub markdown: String,
    pub html: String,
}

/// The examples of a specification in its `spec.txt` form: each between a
/// line of 32 backticks followed by `example` and a line of 32 backticks,
/// Markdown and HTML separated by a line holding a single `.`, and a tab
/// written as `→`.
pub(crate) fn examples(spec: &str) -> Vec<Example> {
    const FENCE: &str = "````````````````````````````````";
    let mut out = Vec::new();
    let mut section = String::new();
    let mut lines = spec.lines();
    let mut number = 0;
    while let Some(line) = lines.next() {
        if let Some(rest) = line
            .strip_prefix(FENCE)
            .and_then(|r| r.strip_prefix(" example"))
        {
            number += 1;
            let mut markdown = String::new();
            let mut html = String::new();
            let mut in_html = false;
            for body in lines.by_ref() {
                if body == FENCE {
                    break;
                }
                if body == "." && !in_html {
                    in_html = true;
                    continue;
                }
                let target = if in_html { &mut html } else { &mut markdown };
                target.push_str(&body.replace('\u{2192}', "\t"));
                target.push('\n');
            }
            out.push(Example {
                number,
                section: section.clone(),
                extension: rest.trim().to_owned(),
                markdown,
                html,
            });
        } else if line.starts_with('#') {
            section = line.trim_start_matches('#').trim().to_owned();
        }
    }
    out
}

/// Runs `examples` and returns the numbers of those whose HTML differs, with
/// a line describing the first few.
pub(crate) fn failures(examples: &[Example], ext: Extensions) -> (BTreeSet<u32>, String) {
    let mut failed = BTreeSet::new();
    let mut report = String::new();
    for example in examples {
        let html = write_html(&parse(&example.markdown, ext), WriteOptions::default());
        if html != example.html {
            if failed.len() < 5 {
                report.push_str(&format!(
                    "\nexample {} ({}):\n{:?}\nwant {:?}\ngot  {:?}\n",
                    example.number, example.section, example.markdown, example.html, html
                ));
            }
            failed.insert(example.number);
        }
    }
    (failed, report)
}

/// Compares what failed with what is pending.
pub(crate) fn check(name: &str, examples: &[Example], ext: Extensions, pending: &[u32]) {
    let (failed, report) = failures(examples, ext);
    let pending: BTreeSet<u32> = pending.iter().copied().collect();
    let unexpected: Vec<_> = failed.difference(&pending).collect();
    let now_passing: Vec<_> = pending.difference(&failed).collect();
    assert!(
        unexpected.is_empty() && now_passing.is_empty(),
        "{name}: {} failed that are not pending: {unexpected:?}\n\
         {} pending now pass (take them off the list): {now_passing:?}\n{report}",
        unexpected.len(),
        now_passing.len(),
    );
}

#[test]
fn the_specification_has_652_examples() {
    let all = examples(COMMONMARK);
    assert_eq!(all.len(), 652);
    assert!(all.iter().all(|e| e.extension.is_empty()));
    assert_eq!(all[0].section, "Tabs");
}

#[test]
fn commonmark_examples() {
    check(
        "CommonMark 0.31.2",
        &examples(COMMONMARK),
        Extensions::default(),
        PENDING,
    );
}

/// GFM 0.29's extension examples (its other examples are CommonMark 0.29's,
/// which 0.31.2 supersedes), with the extensions on. `disabled` marks the
/// task list examples, which cmark-gfm's own runner leaves out. The
/// `tagfilter` example is not run: raw HTML passes through as written, and
/// the page it is shown in stops what it would filter.
#[test]
fn gfm_extension_examples() {
    let gfm: Vec<Example> = examples(GFM)
        .into_iter()
        .filter(|e| !e.extension.is_empty() && e.extension != "tagfilter")
        .collect();
    assert_eq!(gfm.len(), 23);
    check("GFM 0.29", &gfm, Extensions::all(), GFM_PENDING);
}

/// GFM examples the parser does not reach yet: the autolink extension.
const GFM_PENDING: &[u32] = &[621, 622, 623, 624, 625, 626, 627, 628, 629, 630, 631];
