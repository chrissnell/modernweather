//! The rendered pages: the station page, which `web/` builds and this fills in per website,
//! and the three that are static files.
//!
//! | Page | Here | Why |
//! |---|---|---|
//! | the station page | `web/build/index.html` + `templates/station-head.html` | the page is a Svelte app reading the data API; only its `<head>` differs per website |
//! | `portal.html.tmpl` | `assets/portal.html` + the data client `web/` builds | **it consumes nothing** (**D-75**) |
//! | `privacy.html` | `assets/privacy.html` | already static |
//! | `support.html` | `assets/support.html` | already static |
//!
//! # What a website puts in the page
//!
//! Three values, all in the `<head>`, through an askama template so `GoHtmlEscaper` escapes
//! them: the title, the daemon's version (which the footer reads) and the App Store banner.
//! Everything else -- the station, its location, radar, which panels to show -- the page
//! asks `GetSite` for, the same call the iOS app makes.
//!
//! The built page marks the two places: it carries `<title>Weather Station</title>`, so
//! `pnpm dev` has a title, and `<!--mw:head-->` where the rest goes. [`fill`] replaces the
//! first with nothing and the second with the rendered head;
//! [`tests::the_embedded_page_carries_both_marks`] fails a build whose page lost either.

use askama::Template;

use crate::config::SiteView;

/// The title `web/index.html` carries for `pnpm dev`, removed when the real one goes in.
pub const TITLE_MARK: &str = "<title>Weather Station</title>";

/// Where the website's `<head>` values go.
pub const HEAD_MARK: &str = "<!--mw:head-->";

/// What `/` answers on a build made without `pnpm build` in `web/`.
///
/// A sentence rather than an empty document, for `mw-api-mgmt`'s reason: `cargo build` must
/// not need Node, and `cargo xtask dist` is what keeps a release from shipping this
/// (**D-58**).
///
/// `rust-embed` tells cargo only about the files it found, so a `pnpm build` after a build
/// that embedded just `.gitkeep` does not make cargo rebuild this crate. Hence the
/// `cargo clean -p mw-web`.
const NOT_BUILT: &str =
    "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Weather Station</title>\n\
<p>This copy of modernweather was built without its station page. Run \
<code>cargo xtask web</code> and <code>cargo clean -p mw-web</code>, then build the daemon \
again.</p>\n";

/// The website's part of the `<head>`.
#[derive(Template)]
#[template(path = "station-head.html")]
struct Head<'a> {
    name: &'a str,
    version: &'a str,
    /// Empty leaves the App Store banner out.
    apple_app_id: &'a str,
}

/// Why a page could not be rendered.
///
/// A `Display` impl in the context failing is the one way, and with three `&str` fields it
/// cannot; the type stays so that a field added later surfaces the error rather than
/// swallowing it.
#[derive(Debug, thiserror::Error)]
#[error("the website page could not be rendered")]
pub struct RenderError {
    #[from]
    #[source]
    source: askama::Error,
}

impl mw_types::Classify for RenderError {
    /// Fatal: a build defect, not an operational condition.
    fn class(&self) -> mw_types::Class {
        mw_types::Class::Fatal
    }
}

/// One website's station page.
pub fn weather_station(site: &SiteView, version: &str) -> Result<String, RenderError> {
    match crate::station::index() {
        Some(index) => fill(index, site, version),
        None => Ok(NOT_BUILT.to_owned()),
    }
}

/// `index` with the website's `<head>` values in place of the marks.
pub fn fill(index: &str, site: &SiteView, version: &str) -> Result<String, RenderError> {
    let head = Head {
        name: &site.name,
        version,
        apple_app_id: &site.apple_app_id,
    }
    .render()?;
    Ok(index
        .replacen(TITLE_MARK, "", 1)
        .replacen(HEAD_MARK, &head, 1))
}

/// Where `assets/portal.html` links its data client.
pub const PORTAL_DATA_MARK: &str = "<!--mw:portal-data-->";

/// The portal page, which consumes nothing (**D-75**), with its data client linked: the
/// same `WeatherData` reads the station page makes. A build made without `pnpm build` links
/// nothing, and the page says it cannot load the weather.
pub fn portal() -> &'static [u8] {
    static PAGE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    PAGE.get_or_init(|| {
        let page = std::str::from_utf8(crate::assets::must_get("portal.html"))
            .expect("portal.html is UTF-8");
        page.replacen(PORTAL_DATA_MARK, &portal_data_tag(), 1)
            .into_bytes()
    })
}

/// What [`PORTAL_DATA_MARK`] becomes: the client's `<script>`, or nothing on a build made
/// without `pnpm build`.
pub fn portal_data_tag() -> String {
    tag_for(crate::station::portal_script().as_deref())
}

fn tag_for(script: Option<&str>) -> String {
    script
        .map(|src| format!("<script type=\"module\" src=\"{src}\"></script>"))
        .unwrap_or_default()
}

/// `/privacy`, which the Go handler reads straight from the asset filesystem.
pub fn privacy() -> &'static [u8] {
    crate::assets::must_get("privacy.html")
}

/// `/support`, likewise.
pub fn support() -> &'static [u8] {
    crate::assets::must_get("support.html")
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = "<head>\n    <title>Weather Station</title>\n    <!--mw:head-->\n    <link rel=\"icon\">\n</head>";

    fn site() -> SiteView {
        crate::config::tests::suncrest()
    }

    #[test]
    fn the_head_carries_the_title_version_and_app_banner() {
        let html = fill(INDEX, &site(), "1.2.3").expect("renders");
        assert_eq!(
            html,
            "<head>\n    \n    <title>Suncrest Live Weather - Weather Station</title>\n    \
             <meta name=\"mw-version\" content=\"1.2.3\">\n    \
             <meta name=\"apple-itunes-app\" content=\"app-id=6755874087\">\n    \
             <link rel=\"icon\">\n</head>"
        );
    }

    #[test]
    fn an_empty_apple_app_id_leaves_the_banner_out() {
        let mut bare = site();
        bare.apple_app_id = String::new();
        let html = fill(INDEX, &bare, "1.2.3").expect("renders");
        assert!(!html.contains("apple-itunes-app"));
        assert!(html.contains("content=\"1.2.3\">\n    <link"), "{html}");
    }

    /// **D-38**: a station name is data, in Go's spellings.
    #[test]
    fn a_hostile_station_name_is_escaped() {
        let mut hostile = site();
        hostile.name = "</title><script>alert('x')</script>".into();
        let html = fill(INDEX, &hostile, "1").expect("renders");
        assert!(html.contains("&lt;/title&gt;&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;"));
        assert!(!html.contains("<script>"));
    }

    /// A page built without either mark would serve one website's title as every website's,
    /// or none at all. Only checked when `pnpm build` has run: `cargo test` must not need Node.
    #[test]
    fn the_embedded_page_carries_both_marks() {
        let Some(index) = crate::station::index() else {
            return;
        };
        assert_eq!(index.matches(TITLE_MARK).count(), 1, "the dev title, once");
        assert_eq!(index.matches(HEAD_MARK).count(), 1, "the head mark, once");
    }

    #[test]
    fn the_data_client_is_a_module_script_or_nothing() {
        assert_eq!(
            tag_for(Some("/web/portal-data-abc.js")),
            "<script type=\"module\" src=\"/web/portal-data-abc.js\"></script>"
        );
        assert_eq!(tag_for(None), "");
    }

    /// The asset carries the mark once, and a built page links the client in its place.
    #[test]
    fn the_portal_carries_the_mark_and_links_a_built_client() {
        let asset = std::str::from_utf8(crate::assets::must_get("portal.html")).expect("utf-8");
        assert_eq!(asset.matches(PORTAL_DATA_MARK).count(), 1);
        let served = std::str::from_utf8(portal()).expect("utf-8");
        assert!(!served.contains(PORTAL_DATA_MARK));
        if let Some(src) = crate::station::portal_script() {
            assert!(served.contains(&format!("src=\"{src}\"")));
        }
    }

    #[test]
    fn the_three_static_pages_are_embedded() {
        assert!(!portal().is_empty());
        assert!(!privacy().is_empty());
        assert!(!support().is_empty());
    }
}
