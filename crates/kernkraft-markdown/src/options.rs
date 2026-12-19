// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The comrak options every render uses.

use comrak::Options;

/// The extensions of Kern Android's preview, plus source lines on every
/// block and raw HTML passed through.
pub(crate) fn options() -> Options<'static> {
    let mut options = Options::default();
    let extension = &mut options.extension;
    extension.table = true;
    extension.strikethrough = true;
    extension.tasklist = true;
    extension.autolink = true;
    extension.footnotes = true;
    extension.inline_footnotes = true;
    extension.alerts = true;
    extension.math_dollars = true;
    extension.math_code = true;
    extension.shortcodes = true;
    // GitHub's heading ids, with no prefix: `# Head` gets `id="head"`.
    extension.header_id_prefix = Some(String::new());
    extension.front_matter_delimiter = Some("---".to_owned());
    options.render.sourcepos = true;
    // Raw HTML passes through as written; the page isolates it.
    options.render.r#unsafe = true;
    options
}
