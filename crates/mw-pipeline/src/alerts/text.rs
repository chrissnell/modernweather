//! Turning a stored Aeris alert into what the weather page shows: its level, a readable
//! name, labelled sections, a plain summary and the issuing office. Pure functions, no I/O.

use serde::Serialize;

/// How urgent an alert is. The order is the page's order: warnings first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Warning,
    Watch,
    Advisory,
    Statement,
}

/// The labelled parts of an NWS product. Only the keys found are serialised.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Sections {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
    #[serde(rename = "where", skip_serializing_if = "Option::is_none")]
    pub where_: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impacts: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<String>,
}

/// `data.details.type`, the alert's type code ("WS.W", "SPS").
pub fn type_code(data: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    value
        .get("details")?
        .get("type")?
        .as_str()
        .map(str::to_owned)
}

/// The level a type code shows as, or `None` for one the page does not show.
///
/// VTEC codes (`PP.S`) by their significance letter. Some US alerts arrive only as a
/// three-letter product code -- a Special Weather Statement is always `SPS` -- so those are
/// listed. Outlooks, short-term forecasts, civil messages and non-US codes are `None`.
pub fn level_of(code: &str) -> Option<Level> {
    match code {
        "SPS" | "SVS" | "FFS" | "FLS" | "MWS" | "AQA" => return Some(Level::Statement),
        "FFW" | "AVW" | "CFW" | "RFW" => return Some(Level::Warning),
        "FFA" | "AVA" => return Some(Level::Watch),
        _ => {}
    }
    let (phenomenon, significance) = code.split_once('.')?;
    if phenomenon.len() != 2 || significance.contains('.') {
        return None;
    }
    match significance {
        "W" => Some(Level::Warning),
        "A" => Some(Level::Watch),
        "Y" => Some(Level::Advisory),
        "S" => Some(Level::Statement),
        _ => None,
    }
}

/// Words kept lower-case inside a name.
const SMALL_WORDS: &[&str] = &[
    "a", "an", "and", "as", "at", "but", "by", "for", "from", "in", "of", "on", "or", "the", "to",
    "with",
];

/// "WINTER STORM WARNING" -> "Winter Storm Warning"; short words lower-case except first.
pub fn title_case(name: &str) -> String {
    name.split_whitespace()
        .enumerate()
        .map(|(i, word)| {
            let lower = word.to_lowercase();
            if i > 0 && SMALL_WORDS.contains(&lower.as_str()) {
                lower
            } else {
                capitalise(&lower)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Upper-cases the first letter and any letter after `-` or `/`.
fn capitalise(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut start = true;
    for c in word.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        start = c == '-' || c == '/';
    }
    out
}

#[derive(Debug, Clone, Copy)]
enum Key {
    What,
    Where,
    When,
    Impacts,
    Actions,
    /// A marker the page has no label for (`* ADDITIONAL DETAILS...`). It ends the section
    /// before it and its text is not kept.
    Other,
}

const ACTIONS_MARKER: &str = "PRECAUTIONARY/PREPAREDNESS ACTIONS...";

/// A section marker and the text after it on the same line.
fn marker(line: &str) -> Option<(Key, &str)> {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix(ACTIONS_MARKER) {
        return Some((Key::Actions, rest));
    }
    let rest = t.strip_prefix("* ")?;
    let (label, after) = rest.split_once("...")?;
    if label.is_empty()
        || !label
            .chars()
            .all(|c| c.is_ascii_uppercase() || c == ' ' || c == '/')
    {
        return None;
    }
    let key = match label {
        "WHAT" => Key::What,
        "WHERE" => Key::Where,
        "WHEN" => Key::When,
        "IMPACTS" => Key::Impacts,
        _ => Key::Other,
    };
    Some((key, after))
}

/// `&&` and `$$` close an NWS product segment.
fn is_end(line: &str) -> bool {
    matches!(line.trim(), "&&" | "$$")
}

/// Joins wrapped lines into paragraphs separated by a blank line (`\n\n`). `None` if empty.
fn paragraphs<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut paras: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in lines {
        let t = line.trim();
        if t.is_empty() {
            if !current.is_empty() {
                paras.push(std::mem::take(&mut current));
            }
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(t);
        }
    }
    if !current.is_empty() {
        paras.push(current);
    }
    if paras.is_empty() {
        None
    } else {
        Some(paras.join("\n\n"))
    }
}

impl Sections {
    /// Whether nothing was found, which is when the page shows the summary instead.
    pub fn is_empty(&self) -> bool {
        self == &Sections::default()
    }

    /// Keeps the first occurrence of a section.
    fn set(&mut self, key: Key, lines: &[&str]) {
        let slot = match key {
            Key::What => &mut self.what,
            Key::Where => &mut self.where_,
            Key::When => &mut self.when,
            Key::Impacts => &mut self.impacts,
            Key::Actions => &mut self.actions,
            Key::Other => return,
        };
        if slot.is_none() {
            *slot = paragraphs(lines.iter().copied());
        }
    }
}

/// Splits on `* WHAT...`, `* WHERE...`, `* WHEN...`, `* IMPACTS...` and
/// `PRECAUTIONARY/PREPAREDNESS ACTIONS...`, joining wrapped lines and keeping the text's
/// own case.
pub fn sections(text: &str) -> Sections {
    let mut out = Sections::default();
    let mut current: Option<(Key, Vec<&str>)> = None;
    for line in text.lines() {
        if let Some((key, rest)) = marker(line) {
            if let Some((k, lines)) = current.take() {
                out.set(k, &lines);
            }
            current = Some((key, vec![rest]));
        } else if is_end(line) {
            if let Some((k, lines)) = current.take() {
                out.set(k, &lines);
            }
        } else if let Some((_, lines)) = current.as_mut() {
            lines.push(line);
        }
    }
    if let Some((k, lines)) = current.take() {
        out.set(k, &lines);
    }
    out
}

/// The text as plain paragraphs: `* ` markers and `&&`/`$$` removed, wrapped lines
/// joined, and a `...HEADLINE...` paragraph unwrapped from its dots.
pub fn summary(text: &str) -> String {
    let lines = text.lines().filter(|l| !is_end(l)).map(|l| {
        let t = l.trim_start();
        t.strip_prefix("* ").unwrap_or(t)
    });
    paragraphs(lines)
        .unwrap_or_else(String::new)
        .split("\n\n")
        .map(|p| {
            p.strip_prefix("...")
                .and_then(|s| s.strip_suffix("..."))
                .map_or(p, str::trim)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The VTEC action ("NEW", "CON", "EXP", ...) of the line in `body_full` for `code`.
///
/// A P-VTEC line is `/k.aaa.cccc.pp.s.####.start-end/`. It is matched on the alert's own
/// `pp.s` because one segment can carry two: an upgrade lists the advisory it ends and the
/// warning it starts. `None` for a product code (`SPS`) or a text with no matching line.
pub fn vtec_action<'a>(body_full: &'a str, code: &str) -> Option<&'a str> {
    let (phenomenon, significance) = code.split_once('.')?;
    body_full.lines().find_map(|line| {
        let inner = line.trim().strip_prefix('/')?.strip_suffix('/')?;
        let mut parts = inner.split('.');
        let _class = parts.next()?;
        let action = parts.next()?;
        let _office = parts.next()?;
        (parts.next()? == phenomenon && parts.next()? == significance).then_some(action)
    })
}

/// Whether a VTEC action means the alert is over: cancelled, expired, or replaced by an
/// upgrade. Aeris lists these products under their own ids until the original expiry, and
/// the page must not show them as in effect.
pub fn ends_the_alert(action: &str) -> bool {
    matches!(action, "CAN" | "EXP" | "UPG")
}

/// The issuing office's line from the full product, "National Weather Service Boulder CO".
///
/// Searched for rather than taken from a fixed line, because a real product starts with
/// WMO header lines before it.
pub fn office(body_full: &str) -> Option<String> {
    body_full
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("National Weather Service "))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINTER: &str = include_str!("../../tests/fixtures/nws/winter-storm-warning.txt");
    const WIND: &str = include_str!("../../tests/fixtures/nws/wind-advisory.txt");
    const SPS: &str = include_str!("../../tests/fixtures/nws/special-weather-statement.txt");
    const FLOOD: &str = include_str!("../../tests/fixtures/nws/flood-watch.txt");
    // Real `body` texts from a running instance (NWS Salt Lake City, 5 December 2026).
    const SLC: &str = include_str!("../../tests/fixtures/nws/slc-winter-weather-advisory.txt");
    const SLC_EXPIRING: &str =
        include_str!("../../tests/fixtures/nws/slc-winter-weather-advisory-expiring.txt");
    const SLC_FULL: &str =
        include_str!("../../tests/fixtures/nws/slc-winter-weather-advisory-full.txt");
    const SLC_EXPIRING_FULL: &str =
        include_str!("../../tests/fixtures/nws/slc-winter-weather-advisory-expiring-full.txt");

    #[test]
    fn the_type_code_is_read_from_details_type() {
        assert_eq!(
            type_code(r#"{"id":"x","details":{"type":"WS.W","name":"WINTER STORM WARNING"}}"#),
            Some("WS.W".to_string())
        );
        assert_eq!(type_code(r#"{"id":"x","details":{}}"#), None);
        assert_eq!(type_code(r#"{"id":"x"}"#), None);
        assert_eq!(type_code("not json"), None);
    }

    #[test]
    fn the_vtec_suffix_gives_the_level() {
        assert_eq!(level_of("WS.W"), Some(Level::Warning));
        assert_eq!(level_of("FL.A"), Some(Level::Watch));
        assert_eq!(level_of("WI.Y"), Some(Level::Advisory));
        assert_eq!(level_of("HU.S"), Some(Level::Statement));
    }

    #[test]
    fn an_unknown_suffix_or_shape_is_dropped() {
        assert_eq!(level_of("WS.N"), None);
        assert_eq!(level_of("AW.TS.MD"), None, "non-US severity code");
        assert_eq!(level_of("AW.UK.S"), None, "three parts");
        assert_eq!(level_of("HWO"), None, "an outlook");
        assert_eq!(level_of("NOW"), None, "a short-term forecast");
        assert_eq!(level_of("CEM"), None, "a civil emergency message");
        assert_eq!(level_of(""), None);
    }

    /// Xweather sends some US alerts as three-letter product codes, and a Special Weather
    /// Statement only that way.
    #[test]
    fn the_three_letter_codes_have_their_levels() {
        assert_eq!(level_of("SPS"), Some(Level::Statement));
        assert_eq!(level_of("SVS"), Some(Level::Statement));
        assert_eq!(level_of("FFS"), Some(Level::Statement));
        assert_eq!(level_of("FLS"), Some(Level::Statement));
        assert_eq!(level_of("MWS"), Some(Level::Statement));
        assert_eq!(level_of("AQA"), Some(Level::Statement));
        assert_eq!(level_of("FFW"), Some(Level::Warning));
        assert_eq!(level_of("AVW"), Some(Level::Warning));
        assert_eq!(level_of("CFW"), Some(Level::Warning));
        assert_eq!(level_of("RFW"), Some(Level::Warning));
        assert_eq!(level_of("FFA"), Some(Level::Watch));
        assert_eq!(level_of("AVA"), Some(Level::Watch));
    }

    #[test]
    fn levels_sort_warning_first() {
        let mut levels = vec![
            Level::Statement,
            Level::Watch,
            Level::Advisory,
            Level::Warning,
        ];
        levels.sort();
        assert_eq!(
            levels,
            vec![
                Level::Warning,
                Level::Watch,
                Level::Advisory,
                Level::Statement
            ]
        );
    }

    #[test]
    fn names_are_title_cased_with_short_words_lower_case() {
        assert_eq!(title_case("WINTER STORM WARNING"), "Winter Storm Warning");
        assert_eq!(title_case("WIND CHILL ADVISORY"), "Wind Chill Advisory");
        assert_eq!(title_case("AIR QUALITY ALERT"), "Air Quality Alert");
        assert_eq!(
            title_case("HURRICANE FORCE WIND WARNING"),
            "Hurricane Force Wind Warning"
        );
        assert_eq!(
            title_case("SMALL CRAFT ADVISORY FOR HAZARDOUS SEAS"),
            "Small Craft Advisory for Hazardous Seas"
        );
        assert_eq!(title_case("A TEST OF THE SYSTEM"), "A Test of the System");
        assert_eq!(
            title_case("LAKE-EFFECT SNOW WARNING"),
            "Lake-Effect Snow Warning"
        );
        assert_eq!(title_case(""), "");
    }

    #[test]
    fn a_winter_storm_warning_splits_into_all_five_sections() {
        let s = sections(WINTER);
        assert_eq!(
            s.what.as_deref(),
            Some("Heavy snow expected. Total snow accumulations of 8 to 14 inches. Winds gusting as high as 40 mph.")
        );
        assert_eq!(
            s.where_.as_deref(),
            Some("Front Range Foothills and the Palmer Divide.")
        );
        assert_eq!(
            s.when.as_deref(),
            Some("From noon Saturday to 6 AM MST Monday.")
        );
        assert_eq!(
            s.impacts.as_deref(),
            Some("Travel could be very difficult to impossible. Areas of blowing snow could significantly reduce visibility.")
        );
        assert_eq!(
            s.actions.as_deref(),
            Some("If you must travel, keep an extra flashlight, food, and water in your vehicle in case of an emergency.\n\nThe latest road conditions can be obtained by calling 5 1 1.")
        );
    }

    #[test]
    fn an_unrecognised_marker_ends_the_section_before_it_and_is_not_kept() {
        let s = sections(WIND);
        assert_eq!(
            s.impacts.as_deref(),
            Some("Gusty winds will blow around unsecured objects. Tree limbs could be blown down and a few power outages may result.")
        );
        assert_eq!(s.actions, None);
        assert_eq!(
            s.what.as_deref(),
            Some("West winds 25 to 35 mph with gusts up to 60 mph.")
        );
    }

    #[test]
    fn a_missing_section_is_absent_and_the_rest_are_found() {
        let s = sections(FLOOD);
        assert_eq!(s.impacts, None);
        assert_eq!(
            s.when.as_deref(),
            Some("From Sunday afternoon through Monday evening.")
        );
        assert_eq!(
            s.actions.as_deref(),
            Some("You should monitor later forecasts and be alert for possible Flood Warnings.")
        );
    }

    #[test]
    fn a_product_with_no_markers_has_no_sections_and_a_clean_summary() {
        assert_eq!(sections(SPS), Sections::default());
        assert_eq!(
            summary(SPS),
            "SNOW SQUALLS POSSIBLE THIS AFTERNOON\n\nScattered snow squalls are expected to develop across the plains this afternoon. Visibility could drop below one quarter mile in heavier snow, with brief accumulations of up to half an inch.\n\nMotorists should be prepared for rapidly changing road conditions."
        );
    }

    #[test]
    fn the_summary_drops_markers_and_joins_wrapped_lines() {
        let text = "* WHAT...Snow.\n\n* WHERE...The\nfoothills.\n&&";
        assert_eq!(summary(text), "WHAT...Snow.\n\nWHERE...The foothills.");
    }

    #[test]
    fn crlf_line_endings_are_handled() {
        let s = sections("* WHAT...Heavy\r\nsnow.\r\n\r\n* WHERE...Hills.\r\n");
        assert_eq!(s.what.as_deref(), Some("Heavy snow."));
        assert_eq!(s.where_.as_deref(), Some("Hills."));
    }

    #[test]
    fn the_office_is_found_after_the_wmo_header() {
        let full = "WWUS45 KBOU 051500\nWSWBOU\n\nURGENT - WINTER WEATHER MESSAGE\nNational Weather Service Boulder CO\n800 AM MST Fri Dec 5 2026\n";
        assert_eq!(
            office(full),
            Some("National Weather Service Boulder CO".to_string())
        );
    }

    #[test]
    fn the_office_is_found_on_the_second_line_too() {
        let full = "URGENT - WINTER WEATHER MESSAGE\nNational Weather Service Boulder CO\n\n* WHAT...Snow.";
        assert_eq!(
            office(full),
            Some("National Weather Service Boulder CO".to_string())
        );
    }

    #[test]
    fn no_office_line_is_none() {
        assert_eq!(office("Expired advisory, full text."), None);
        assert_eq!(office(""), None);
    }

    #[test]
    fn a_real_advisory_splits_into_its_four_sections() {
        let s = sections(SLC);
        assert_eq!(
            s.what.as_deref(),
            Some("Snow. Additional snow accumulations 2 to 6 inches with local amounts up to 8 inches.")
        );
        assert_eq!(
            s.where_.as_deref(),
            Some("The Wasatch Mountains, Western Uinta Mountains, Wasatch Plateau/Book Cliffs, and Central Mountains.")
        );
        assert_eq!(s.when.as_deref(), Some("Until 5 AM MST Sunday."));
        assert_eq!(
            s.impacts.as_deref(),
            Some("Winter driving conditions are expected.")
        );
        assert_eq!(s.actions, None);
    }

    #[test]
    fn a_real_expiring_notice_has_no_sections_and_reads_as_one_paragraph() {
        assert!(sections(SLC_EXPIRING).is_empty());
        assert_eq!(
            summary(SLC_EXPIRING),
            "Precipitation will continue to taper off tonight across the Wasatch Mountains, central Utah mountains, Wasatch Back, Bear River Valley, and southwest Wyoming. Very little or no additional accumulation is expected."
        );
    }

    #[test]
    fn the_vtec_action_is_read_from_the_line_for_the_alerts_own_code() {
        assert_eq!(vtec_action(SLC_FULL, "WW.Y"), Some("CON"));
        assert_eq!(vtec_action(SLC_EXPIRING_FULL, "WW.Y"), Some("EXP"));
        assert_eq!(vtec_action(SLC_FULL, "WS.W"), None, "no line for that code");
        assert_eq!(
            vtec_action(SLC_FULL, "SPS"),
            None,
            "no VTEC for a product code"
        );
        assert_eq!(vtec_action("", "WW.Y"), None);
    }

    /// An upgrade carries the ended advisory and the new warning in one segment.
    #[test]
    fn an_upgrade_names_each_alert_with_its_own_action() {
        let full = "/O.UPG.KBOU.WW.Y.0005.261205T1800Z-261206T1200Z/\n\
                    /O.NEW.KBOU.WS.W.0003.261205T1800Z-261206T1200Z/\n";
        assert_eq!(vtec_action(full, "WW.Y"), Some("UPG"));
        assert_eq!(vtec_action(full, "WS.W"), Some("NEW"));
    }

    #[test]
    fn cancellations_expiries_and_upgrades_end_an_alert() {
        for action in ["CAN", "EXP", "UPG"] {
            assert!(ends_the_alert(action), "{action}");
        }
        for action in ["NEW", "CON", "EXT", "EXA", "EXB", "COR", "ROU"] {
            assert!(!ends_the_alert(action), "{action}");
        }
    }
}
