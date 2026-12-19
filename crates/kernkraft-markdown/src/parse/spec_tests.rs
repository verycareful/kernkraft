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

use super::parse;
use crate::write::{write_html, WriteOptions};

const COMMONMARK: &str = include_str!("../../tests/spec/commonmark-0.31.2-spec.txt");

/// Examples (by their number in the specification) that need a construct
/// the parser does not have yet.
#[rustfmt::skip]
const PENDING: &[u32] = &[
    4, 5, 6, 7, 9, 12, 14, 15, 16, 17, 20, 21, 22, 23, 24, 25, 26, 27, 31, 32, 33, 34, 35, 37, 38,
    39, 40, 41, 42, 56, 57, 60, 61, 65, 66, 76, 80, 81, 82, 92, 93, 94, 99, 101, 102, 106, 108,
    109, 121, 128, 138, 145, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159, 160, 161,
    162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175, 176, 177, 178, 179, 180,
    181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191, 192, 193, 194, 195, 196, 198, 200, 201,
    202, 203, 204, 205, 206, 207, 208, 210, 214, 215, 216, 217, 218, 226, 228, 229, 230, 232, 233,
    234, 235, 236, 237, 238, 239, 240, 241, 242, 243, 244, 245, 246, 247, 248, 249, 250, 251, 252,
    253, 254, 255, 256, 257, 258, 259, 260, 262, 263, 264, 265, 267, 268, 270, 271, 273, 274, 276,
    277, 278, 279, 280, 281, 282, 283, 284, 286, 287, 288, 290, 291, 292, 293, 294, 295, 296, 297,
    298, 299, 300, 301, 302, 303, 305, 306, 307, 308, 309, 310, 311, 312, 313, 314, 315, 316, 317,
    318, 319, 320, 321, 322, 323, 324, 325, 326, 327, 328, 329, 330, 331, 332, 333, 334, 335, 336,
    337, 338, 339, 340, 341, 342, 343, 344, 345, 346, 349, 350, 355, 356, 357, 364, 369, 370, 373,
    376, 377, 378, 381, 382, 389, 390, 393, 394, 395, 396, 399, 402, 403, 404, 405, 406, 407, 408,
    409, 410, 411, 412, 413, 414, 415, 416, 417, 418, 419, 422, 423, 424, 425, 426, 427, 428, 429,
    430, 431, 432, 433, 437, 438, 440, 441, 442, 443, 444, 445, 446, 447, 449, 450, 452, 453, 454,
    455, 456, 457, 458, 459, 460, 461, 462, 463, 464, 465, 466, 467, 468, 469, 470, 471, 472, 473,
    474, 475, 476, 477, 478, 479, 480, 481, 482, 483, 484, 485, 486, 487, 489, 491, 492, 493, 494,
    495, 496, 498, 499, 500, 501, 502, 503, 504, 505, 506, 507, 509, 510, 512, 514, 515, 516, 517,
    518, 519, 520, 521, 522, 523, 524, 525, 526, 527, 528, 529, 530, 531, 532, 533, 534, 535, 536,
    537, 538, 539, 540, 541, 542, 543, 544, 545, 549, 550, 553, 554, 555, 556, 557, 558, 559, 560,
    561, 562, 563, 564, 565, 566, 567, 568, 569, 570, 571, 572, 573, 574, 575, 576, 577, 578, 579,
    580, 581, 582, 583, 584, 585, 586, 587, 588, 589, 591, 592, 593, 594, 595, 596, 597, 598, 599,
    600, 601, 603, 604, 605, 606, 613, 614, 615, 616, 617, 623, 625, 626, 627, 628, 629, 630, 631,
    632, 633, 634, 635, 636, 637, 638, 639, 640, 641, 642, 643,
];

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
pub(crate) fn failures(examples: &[Example]) -> (BTreeSet<u32>, String) {
    let mut failed = BTreeSet::new();
    let mut report = String::new();
    for example in examples {
        let html = write_html(&parse(&example.markdown), WriteOptions::default());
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
pub(crate) fn check(name: &str, examples: &[Example], pending: &[u32]) {
    let (failed, report) = failures(examples);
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
    check("CommonMark 0.31.2", &examples(COMMONMARK), PENDING);
}
