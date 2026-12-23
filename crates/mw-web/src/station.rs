//! The station page's build, embedded: `web/build/`, which `pnpm build` in `web/` writes.
//!
//! Two kinds of file, two cache policies, as in `mw-api-mgmt`'s bundle. `index.html` is
//! filled in per website by [`crate::page`] and served at `/` with `no-cache`. Everything
//! else is under `/web/` with a content hash in its name, so it is immutable for a year:
//! a new release names new files, and the `no-cache` page is what points at them.
//!
//! `web/build/.gitkeep` is committed so the folder exists on a fresh clone; `rust-embed`
//! refuses a missing one at compile time. A build without the page embeds just that file,
//! and [`index`] says so.

use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, Response, StatusCode};
use rust_embed::Embed;

/// `folder` is relative to the crate root. `debug-embed` is on for `crate::assets`' reason.
#[derive(Embed)]
#[folder = "../../web/build/"]
struct Bundle;

/// One year, for files whose names change when their contents do.
const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// The built page, or `None` on a build made without `pnpm build`.
pub fn index() -> Option<&'static str> {
    match Bundle::get("index.html")?.data {
        std::borrow::Cow::Borrowed(bytes) => std::str::from_utf8(bytes).ok(),
        std::borrow::Cow::Owned(_) => unreachable!(
            "web/build/index.html was loaded from disk; `rust-embed`'s `debug-embed` must stay on"
        ),
    }
}

/// Every embedded path.
pub fn embedded_paths() -> Vec<String> {
    Bundle::iter().map(|p| p.to_string()).collect()
}

/// The portal's data client, `web/portal-data-<hash>.js`, as the path it is served at.
pub fn portal_script() -> Option<String> {
    Bundle::iter()
        .find(|p| p.starts_with("web/portal-data-") && p.ends_with(".js"))
        .map(|p| format!("/{p}"))
}

/// The page's own files, which `vite build` writes under `web/` with hashed names.
fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, e)| e).unwrap_or("") {
        // `.mjs` is the map's worker, which a browser starts only from a JavaScript type.
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "woff2" => "font/woff2",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "json" => "application/json",
        // Nothing else is emitted; an unknown file is not guessed to be text.
        _ => "application/octet-stream",
    }
}

/// A request for `/web/...`, or `None` for any other path.
///
/// `path` has no leading slash. A miss under `/web/` is `None` too, so it gets the asset
/// tree's one 404.
pub fn serve(path: &str, request_headers: &HeaderMap) -> Option<Response<Body>> {
    if !path.starts_with("web/") {
        return None;
    }
    let file = Bundle::get(path)?;
    let etag = crate::assets::etag(&file.metadata.sha256_hash());
    let builder = Response::builder()
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static(content_type(path)),
        )
        .header(header::CACHE_CONTROL, HeaderValue::from_static(IMMUTABLE))
        .header(header::VARY, HeaderValue::from_static("Accept-Encoding"))
        .header(
            header::ETAG,
            HeaderValue::from_str(&etag).unwrap_or(HeaderValue::from_static("\"\"")),
        );
    let response = if crate::assets::if_none_match_matches(request_headers, &etag) {
        builder.status(StatusCode::NOT_MODIFIED).body(Body::empty())
    } else {
        builder
            .status(StatusCode::OK)
            .body(Body::from(file.data.into_owned()))
    };
    response.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_web_folder_is_served() {
        let headers = HeaderMap::new();
        assert!(
            serve("index.html", &headers).is_none(),
            "the page is `/`, not a file"
        );
        assert!(serve("web/nothing-here.js", &headers).is_none());
        assert!(serve("js/weather-app.js", &headers).is_none());
    }

    /// Every hashed file is immutable, the right type, and answers a matching ETag with 304.
    /// Only checked when `pnpm build` has run.
    #[test]
    fn a_built_file_is_immutable_and_revalidates() {
        let Some(path) = embedded_paths().into_iter().find(|p| p.ends_with(".js")) else {
            return;
        };
        let first = serve(&path, &HeaderMap::new()).expect("served");
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(first.headers()[header::CACHE_CONTROL], IMMUTABLE);
        assert_eq!(
            first.headers()[header::CONTENT_TYPE],
            "text/javascript; charset=utf-8"
        );
        let mut again = HeaderMap::new();
        again.insert(header::IF_NONE_MATCH, first.headers()[header::ETAG].clone());
        assert_eq!(
            serve(&path, &again).expect("served").status(),
            StatusCode::NOT_MODIFIED
        );
    }

    /// `rust-embed` tells cargo only about the files it found, so a crate compiled before
    /// `pnpm build` keeps serving the not-built page after it. Catch that here rather than
    /// in a browser.
    #[test]
    fn the_embedded_page_is_the_one_on_disk() {
        let on_disk =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/build/index.html");
        let Ok(on_disk) = std::fs::read_to_string(&on_disk) else {
            assert!(index().is_none(), "a page is embedded but none is on disk");
            return;
        };
        assert_eq!(
            index(),
            Some(on_disk.as_str()),
            "web/build/index.html is not what this crate embedded; run \
             `cargo clean -p mw-web` and build again"
        );
    }

    #[test]
    fn every_built_file_has_a_known_type() {
        for path in embedded_paths() {
            if path == "index.html" || path == ".gitkeep" {
                continue;
            }
            assert_ne!(content_type(&path), "application/octet-stream", "{path}");
        }
    }
}
