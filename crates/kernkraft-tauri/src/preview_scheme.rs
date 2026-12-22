// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The `kern-preview` URI scheme, which serves the Markdown preview page and
//! its bundle (`kernkraft_markdown::bundle_file`) from memory.
//!
//! `kern-preview://localhost/<name>` answers the bundle file `name`, such
//! as `preview.html` or `katex/katex.min.js`, with its MIME type and the
//! preview's content policy ([`PREVIEW_CSP`]). The page sets no policy of
//! its own, so this header is what keeps the raw HTML of a document from
//! running scripts, loading anything from the network, framing or posting
//! a form. Any other name, any other host, and any method but `GET` or
//! `HEAD` are refused. Names are matched exactly against the bundle's list,
//! never resolved as file paths, so no request reaches the disk.

use std::borrow::Cow;

use tauri::http::header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use tauri::http::{Method, Request, Response, StatusCode};

/// The scheme the preview page is served under.
pub const PREVIEW_SCHEME: &str = "kern-preview";

/// The only host the scheme answers for.
const PREVIEW_HOST: &str = "localhost";

/// The content policy of every response: the page's own scripts, styles and
/// fonts from the scheme, inline styles (KaTeX and Mermaid set them),
/// images only as `data:` URLs (local images arrive inlined), and nothing
/// else: no network, no frames, no form posts, no `<base>`.
pub const PREVIEW_CSP: &str = "default-src 'none'; script-src kern-preview:; \
    style-src kern-preview: 'unsafe-inline'; font-src kern-preview:; img-src data:; \
    frame-src 'none'; form-action 'none'; base-uri 'none'";

/// The response of the `kern-preview` scheme to `request`. The plugin
/// registers it; it is public so it can be tested, and served by an app
/// that registers the scheme itself.
#[must_use]
pub fn preview_response(request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return refusal(StatusCode::METHOD_NOT_ALLOWED);
    }
    let uri = request.uri();
    if uri.host() != Some(PREVIEW_HOST) {
        return refusal(StatusCode::NOT_FOUND);
    }
    let name = uri.path().strip_prefix('/').unwrap_or("");
    let Some((bytes, mime)) = kernkraft_markdown::bundle_file(name) else {
        return refusal(StatusCode::NOT_FOUND);
    };
    let body: &'static [u8] = if request.method() == Method::HEAD {
        &[]
    } else {
        bytes
    };
    respond(StatusCode::OK, &content_type(mime), Cow::Borrowed(body))
}

/// `mime` with the charset for text types: the bundle is UTF-8 throughout.
fn content_type(mime: &str) -> String {
    if mime.starts_with("text/") || mime == "image/svg+xml" || mime == "application/json" {
        format!("{mime}; charset=utf-8")
    } else {
        mime.to_owned()
    }
}

fn refusal(status: StatusCode) -> Response<Cow<'static, [u8]>> {
    respond(status, "text/plain; charset=utf-8", Cow::Borrowed(&[]))
}

fn respond(
    status: StatusCode,
    content_type: &str,
    body: Cow<'static, [u8]>,
) -> Response<Cow<'static, [u8]>> {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    // Every value here is visible ASCII, which a header value always takes.
    if let Ok(v) = content_type.parse() {
        headers.insert(CONTENT_TYPE, v);
    }
    headers.insert(
        CONTENT_SECURITY_POLICY,
        tauri::http::HeaderValue::from_static(PREVIEW_CSP),
    );
    headers.insert(
        X_CONTENT_TYPE_OPTIONS,
        tauri::http::HeaderValue::from_static("nosniff"),
    );
    response
}
