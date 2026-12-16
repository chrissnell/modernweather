//! Aeris weather codes: the Weather Icons glyph and the compact description of each.
//!
//! The forecast fetcher stores both beside each period, and the v2 API reads the glyph back
//! by code, so one table serves the two.

/// The thirty-five weather codes, their Weather Icons glyph, and their compact description.
///
/// One table rather than Go's two maps, because the two are keyed identically and a code
/// present in one and absent from the other would be a forecast with an icon and no words
/// (or the reverse) — which two maps make representable and this does not.
///
/// The glyphs are Private Use Area code points from the Weather Icons font and are written
/// as escapes rather than as characters: `\u{f015}` is reviewable in a diff and an invisible
/// PUA character is not. They reach the stored JSON as raw UTF-8, which is what
/// `encoding/json` does with them too — only `<`, `>`, `&`, U+2028 and U+2029 are escaped
/// there, and a PUA code point is none of those.
///
/// Source: <https://www.aerisweather.com/support/docs/api/reference/weather-codes/> as
/// mapped by `internal/controllers/aerisweather/controller.go` at `c3ec9f7`. The duplicates
/// are the Go table's and are deliberate: blowing dust and blowing sand share a glyph, as
/// do the four frozen-mix codes.
pub const WEATHER_CODES: [(&str, &str, &str); 35] = [
    ("A", "\u{f015}", "Hail"),
    ("BD", "\u{f082}", "Blowing Dust"),
    ("BN", "\u{f082}", "Blowing Sand"),
    ("BR", "\u{f014}", "Mist"),
    ("BS", "\u{f064}", "Blowing Snow"),
    ("BY", "\u{f018}", "Blowing Spray"),
    ("F", "\u{f014}", "Fog"),
    ("FC", "\u{f056}", "Funnel Clouds"),
    ("FR", "\u{f0b5}", "Frost"),
    ("H", "\u{f0b6}", "Haze"),
    ("IC", "\u{f076}", "Ice Crystals"),
    ("IF", "\u{f076}", "Ice Fog"),
    ("IP", "\u{f0b5}", "Sleet"),
    ("K", "\u{f062}", "Smoke"),
    ("L", "\u{f01c}", "Drizzle"),
    ("R", "\u{f019}", "Rain"),
    ("RW", "\u{f01a}", "Rain Showers"),
    ("RS", "\u{f017}", "Rain-Snow Mix"),
    ("SI", "\u{f0b5}", "Snow-Sleet Mix"),
    ("WM", "\u{f0b5}", "Wintry Mix"),
    ("S", "\u{f01b}", "Snow"),
    ("SW", "\u{f064}", "Snow Showers"),
    ("T", "\u{f01e}", "Thunderstorms"),
    ("UP", "\u{f019}", "Unknown Precip"),
    ("VA", "\u{f0c8}", "Volcanic Ash"),
    ("WP", "\u{f056}", "Waterspouts"),
    ("ZF", "\u{f014}", "Freezing Fog"),
    ("ZL", "\u{f01c}", "Freezing Drizzle"),
    ("ZR", "\u{f019}", "Freezing Rain"),
    ("ZY", "\u{f018}", "Freezing Spray"),
    ("CL", "\u{f00d}", "Clear"),
    ("FW", "\u{f00c}", "Mostly Sunny"),
    ("SC", "\u{f002}", "Partly Cloudy"),
    ("BK", "\u{f07d}", "Mostly Cloudy"),
    ("OV", "\u{f013}", "Cloudy"),
];

/// The glyph and the description for the third segment of a `weatherPrimaryCoded`.
#[must_use]
pub fn weather_code(code: &str) -> Option<(&'static str, &'static str)> {
    WEATHER_CODES
        .iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, glyph, compact)| (*glyph, *compact))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every code in the table yields both a glyph and a description, which is what one
    /// table rather than Go's two maps buys.
    #[test]
    fn every_code_has_a_glyph_and_words() {
        for (code, icon, compact) in WEATHER_CODES {
            assert!(!icon.is_empty(), "{code} has no glyph");
            assert!(!compact.is_empty(), "{code} has no description");
        }
        assert_eq!(WEATHER_CODES.len(), 35, "the Go table's thirty-five codes");
    }

    #[test]
    fn a_code_is_looked_up_by_its_letters() {
        assert_eq!(weather_code("SC"), Some(("\u{f002}", "Partly Cloudy")));
        assert_eq!(weather_code("XX"), None);
    }
}
