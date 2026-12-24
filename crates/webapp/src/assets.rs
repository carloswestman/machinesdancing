//! The front end, embedded at build time from `web/dist` when it's there
//! (build.rs). Without it, `/` says the front end isn't built.

use hyper::StatusCode;
use hyper::header::{self, HeaderValue};

use crate::{App, Body, Resp};

include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

/// No inline style or script: the page is plain.
const NOT_BUILT: &str = "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
<title>webapp</title></head><body><h1>The front end isn't built</h1>\
<p>This webapp binary was built without <code>web/dist</code>, so it has no pages. \
The API is up: <a href=\"/api/instances\">/api/instances</a>.</p></body></html>\n";

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, e)| e) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn respond(status: StatusCode, content_type: &'static str, bytes: &'static [u8]) -> Resp {
    let mut r = hyper::Response::new(Body::Full(Some(hyper::body::Bytes::from_static(bytes))));
    *r.status_mut() = status;
    r.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

/// A file by its exact path; `/` and any path with no file go to the app's
/// own page, which does its routing in the browser. Without a front end,
/// `/` is the plain page and the rest is not found.
pub fn serve(app: &App, path: &str) -> Resp {
    let lookup = |p: &str| app.assets.iter().find(|(u, _)| *u == p).map(|(_, b)| *b);
    if app.assets.is_empty() {
        return if path == "/" {
            respond(
                StatusCode::OK,
                "text/html; charset=utf-8",
                NOT_BUILT.as_bytes(),
            )
        } else {
            respond(
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8",
                b"not found\n",
            )
        };
    }
    let wanted = if path == "/" { "/index.html" } else { path };
    if let Some(bytes) = lookup(wanted) {
        return respond(StatusCode::OK, content_type(wanted), bytes);
    }
    // A path with an extension is a file that isn't there; any other is a
    // route of the single-page app.
    let last = path.rsplit('/').next().unwrap_or_default();
    match lookup("/index.html") {
        Some(index) if !last.contains('.') => {
            respond(StatusCode::OK, "text/html; charset=utf-8", index)
        }
        _ => respond(
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            b"not found\n",
        ),
    }
}
