//! **The acceptance test for the website port: a byte diff against W1's recorded bodies.**
//!
//! `docs/service-architecture.md` §7.1 takes the stronger of the two assertions W1 left
//! available:
//!
//! > The website port is verified by byte-diffing the rendered output against W1's recorded
//! > HTML bodies for the six captured websites. W1 Decision 14 records the full rendered
//! > bodies *as a reference for W3* while asserting only at substring level; this document
//! > takes the stronger assertion.
//!
//! So this test reads the fixtures themselves -- `contract/fixtures/html-portal.json`,
//! `html-privacy.json` and `html-support.json` -- rather than a copy of them, and compares
//! every byte. The conformance suite asserts the same responses at substring level, which is
//! a different and weaker thing; a port that dropped a `<div>` would pass there and fail here.
//!
//! The station page left this test when it became the Svelte app in `web/`: it no longer
//! reproduces Go's bytes, and `html-weather-station` is retired. What a website puts into it
//! is tested in `crate::page`.
//!
//! # The rename, as a patch
//!
//! The Go daemon was RemoteWeather; this one is ModernWeather. The support page names the
//! product and links to its repository, so [`renamed`] rewrites both in the recording
//! before comparing. Nothing else may differ.
//!
//! # The support page's legibility fixes, as a second patch
//!
//! The recorded support page put white text on `#3498db` (3.2:1, under WCAG AA) and left
//! its headings at browser defaults. [`SUPPORT_RESTYLE`] lists each changed declaration;
//! every one must be found in the recording, so the patch cannot silently stop applying.

use std::path::PathBuf;

use mw_web::page;

/// Where `contract/fixtures/` is, from this crate.
fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("contract")
        .join("fixtures")
}

/// One fixture's recorded response body.
fn recorded(name: &str) -> String {
    let path = fixtures().join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let json: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let body = json["response"]["body"]
        .as_str()
        .unwrap_or_else(|| panic!("{} records no body", path.display()))
        .to_string();
    let declared = json["response"]["body_bytes"]
        .as_u64()
        .unwrap_or_else(|| panic!("{} declares no body_bytes", path.display()));
    assert_eq!(
        body.len() as u64,
        declared,
        "{}: the recorded body is not the recorded length, so the fixture itself is wrong",
        path.display()
    );
    body
}

/// Report the first difference as a line number and the two lines, because a 40 kB diff of
/// one byte is unreadable.
///
/// **`lines()` strips a trailing `\r`**, so a CRLF-against-LF divergence reaches the final
/// `panic!` and is reported as "a trailing newline differs" rather than being named by line.
/// Left as it is: the recordings and the template are both LF, nothing in the pipeline
/// rewrites line endings, and the message still fails the test and prints both byte counts.
/// M4-3's code review raised it; this is the record rather than a fix looking for a cause.
fn assert_same_bytes(what: &str, expected: &str, got: &str) {
    if expected == got {
        return;
    }
    let mut line = 1;
    let mut e = expected.lines();
    let mut g = got.lines();
    loop {
        match (e.next(), g.next()) {
            (None, None) => break,
            (a, b) if a == b => line += 1,
            (a, b) => panic!(
                "{what}: line {line} differs\n  recorded: {a:?}\n  rendered: {b:?}\n\
                 (recorded {} bytes, rendered {} bytes)",
                expected.len(),
                got.len()
            ),
        }
    }
    // Every line matched, so the difference is a trailing newline.
    panic!(
        "{what}: the lines are identical and the bytes are not -- a trailing newline \
         differs (recorded {} bytes, rendered {} bytes)",
        expected.len(),
        got.len()
    );
}

/// The recording with the product's name and repository changed from the Go daemon's.
fn renamed(recorded: &str) -> String {
    recorded
        .replace(
            "github.com/chrissnell/remoteweather",
            "github.com/chrissnell/modernweather",
        )
        .replace("RemoteWeather", "ModernWeather")
}

/// Each `(recorded, served)` pair in the support page's `<style>` block.
const SUPPORT_RESTYLE: [(&str, &str); 4] = [
    (
        "        h1 {\n            color: #2c3e50;",
        "        h1 {\n            font-size: 2.25rem;\n            line-height: 1.2;\n            color: #2c3e50;",
    ),
    (
        "        h2 {\n            color: #34495e;",
        "        h2 {\n            font-size: 1.375rem;\n            color: #34495e;",
    ),
    (
        "background-color: #3498db;\n            color: white;",
        "background-color: #1f6fb2;\n            color: white;",
    ),
    ("background-color: #2980b9;", "background-color: #185a91;"),
];

fn restyled_support(recorded: &str) -> String {
    let mut out = recorded.to_string();
    for (from, to) in SUPPORT_RESTYLE {
        assert_eq!(
            out.matches(from).count(),
            1,
            "the support recording must contain {from:?} once"
        );
        out = out.replacen(from, to, 1);
    }
    out
}

/// The recorded portal's JSON data service, which the gRPC client `web/` builds replaced.
const PORTAL_DATA_SERVICE: &str =
    "<script src=\"js/portal-data-service.js\" type=\"text/javascript\"></script>";

/// The recording with its data service swapped for the client the server links.
fn portal_with_grpc_client(recorded: &str) -> String {
    assert_eq!(
        recorded.matches(PORTAL_DATA_SERVICE).count(),
        1,
        "the portal recording must load the data service once"
    );
    recorded.replacen(PORTAL_DATA_SERVICE, &page::portal_data_tag(), 1)
}

/// **D-75**: the portal template consumes nothing, so the port is the file itself, and the
/// one delta is the data client.
#[test]
fn the_portal_page_is_byte_identical_to_the_recording() {
    let portal = portal_with_grpc_client(&recorded("html-portal"));
    let rendered = String::from_utf8(page::portal().to_vec()).expect("the portal page is utf-8");
    assert_same_bytes("html-portal", &portal, &rendered);
    // And `/` on a portal website is the same bytes, which is what `html-portal-root`
    // records.
    assert_same_bytes(
        "html-portal-root",
        &portal_with_grpc_client(&recorded("html-portal-root")),
        &rendered,
    );
}

/// The two static pages, which were already static in the Go tree.
#[test]
fn the_privacy_and_support_pages_are_byte_identical_to_their_recordings() {
    assert_same_bytes(
        "html-privacy",
        &recorded("html-privacy"),
        str::from_utf8(page::privacy()).expect("utf-8"),
    );
    assert_same_bytes(
        "html-support",
        &restyled_support(&renamed(&recorded("html-support"))),
        str::from_utf8(page::support()).expect("utf-8"),
    );
}

/// **The negative control.** A byte diff that cannot fail is worth nothing, so this asserts
/// that a one-character change to a page is caught -- which is the property the tests above
/// rest on.
#[test]
#[should_panic(expected = "differs")]
fn the_byte_diff_catches_a_single_changed_character() {
    let served = str::from_utf8(page::privacy()).expect("utf-8");
    let changed = served.replacen("Privacy", "Privacz", 1);
    assert_ne!(served, changed, "the page names itself");
    assert_same_bytes("negative control", &recorded("html-privacy"), &changed);
}

/// And that the **patches themselves** are load-bearing: the served support page against the
/// unpatched recording must fail, or the restyle would not be being served at all.
#[test]
#[should_panic(expected = "differs")]
fn the_support_page_is_not_identical_to_the_unpatched_recording() {
    assert_same_bytes(
        "unpatched",
        &recorded("html-support"),
        str::from_utf8(page::support()).expect("utf-8"),
    );
}
