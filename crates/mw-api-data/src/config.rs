//! What `api:data` plans from, and the directory a request resolves its website and
//! stations against.

use std::sync::Arc;

use mw_http::HostTable;
use mw_types::units::{Preset, UnitChoice};
use mw_types::{StationKey, WebsiteId};
use tracing::warn;

use crate::component::RouteState;

/// One `config.website` row, with its unit preference resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct WebsiteView {
    pub id: WebsiteId,
    pub name: String,
    pub hostname: String,
    pub page_title: String,
    pub is_portal: bool,
    pub primary_station: Option<StationKey>,
    pub snow_station: Option<StationKey>,
    pub air_quality_station: Option<StationKey>,
    pub units: UnitChoice,
    pub snow_enabled: bool,
    pub air_quality_enabled: bool,
    pub radar_enabled: bool,
    /// Public, as `/stationinfo` has always sent it.
    pub radar_token: String,
    /// What a JSON request's `X-API-Key` must equal. Empty turns the JSON API off; the gRPC
    /// service ignores it.
    pub json_api_key: String,
    /// The "about this station" text, HTML as written in the admin UI.
    pub about_html: String,
}

/// One `config.stations` row.
#[derive(Debug, Clone, PartialEq)]
pub struct StationView {
    pub id: i64,
    pub key: StationKey,
    pub name: String,
    /// The configured device type, such as `davis` or `snowgauge`.
    pub device_type: String,
    pub enabled: bool,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub altitude_m: Option<f64>,
    pub timezone: Option<String>,
}

impl StationView {
    /// Coordinates present and not both zero, as the portal has always read them.
    pub fn position(&self) -> Option<(f64, f64)> {
        match (self.latitude, self.longitude) {
            (Some(lat), Some(lon)) if lat != 0.0 || lon != 0.0 => Some((lat, lon)),
            _ => None,
        }
    }

    pub fn has_location(&self) -> bool {
        self.position().is_some()
    }
}

/// The port and scheme a website's address is built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listener {
    pub port: u16,
    pub tls: bool,
}

pub trait DataConfig {
    fn data_websites(&self) -> &[WebsiteView];
    fn data_stations(&self) -> &[StationView];
    /// The same port and scheme the legacy `/api/stations` reports.
    fn data_listener(&self) -> Listener;
    fn data_route_state(&self) -> Option<&Arc<RouteState>>;
    fn has_latest_snapshot(&self) -> bool;
}

/// A website's stored unit preference as a [`UnitChoice`].
///
/// The schema's `CHECK`s make a bad stored code unreachable; one that gets through anyway
/// is logged and the preset's unit is kept.
pub fn units_from(preset: &str, overrides: &[(&str, Option<&str>)]) -> UnitChoice {
    let mut choice = UnitChoice::from_preset(Preset::from_code(preset).unwrap_or_else(|| {
        warn!(
            preset,
            "a website's unit preset is not one this version knows, so it is served in us units"
        );
        Preset::Us
    }));
    for (quantity, code) in overrides {
        let Some(code) = code else { continue };
        match choice.with(quantity, code) {
            Ok(next) => choice = next,
            Err(e) => warn!(%e, "a website's unit override is ignored"),
        }
    }
    choice
}

#[derive(Debug)]
pub struct Directory {
    websites: Vec<WebsiteView>,
    stations: Vec<StationView>,
    listener: Listener,
    hosts: HostTable,
}

impl Directory {
    /// `websites` and `stations` in id order.
    pub fn new(websites: Vec<WebsiteView>, stations: Vec<StationView>, listener: Listener) -> Self {
        let hosts = HostTable::new(websites.iter().map(|w| (w.hostname.clone(), w.id)));
        Self {
            websites,
            stations,
            listener,
            hosts,
        }
    }

    pub fn websites(&self) -> &[WebsiteView] {
        &self.websites
    }

    pub fn stations(&self) -> &[StationView] {
        &self.stations
    }

    /// The listener's own host rule: exact, then wildcard, then the default website.
    pub fn website_for_host(&self, host: &str) -> Option<&WebsiteView> {
        let id = self.hosts.resolve(host)?;
        self.websites.iter().find(|w| w.id == id)
    }

    /// The stations a website serves, in id order.
    ///
    /// A station website serves its primary, snow and air-quality stations; a portal serves
    /// every station with a location, disabled ones included.
    pub fn in_scope(&self, website: &WebsiteView) -> Vec<&StationView> {
        if website.is_portal {
            return self.stations.iter().filter(|s| s.has_location()).collect();
        }
        let named = [
            &website.primary_station,
            &website.snow_station,
            &website.air_quality_station,
        ];
        self.stations
            .iter()
            .filter(|s| named.iter().any(|k| k.as_ref() == Some(&s.key)))
            .collect()
    }

    pub fn station_in_scope(&self, website: &WebsiteView, id: i64) -> Option<&StationView> {
        self.in_scope(website).into_iter().find(|s| s.id == id)
    }

    pub fn station_by_key(&self, key: &StationKey) -> Option<&StationView> {
        self.stations.iter().find(|s| &s.key == key)
    }

    pub fn is_snow_station(&self, station: &StationView) -> bool {
        self.websites
            .iter()
            .any(|w| w.snow_station.as_ref() == Some(&station.key))
    }

    /// The station website whose primary station this is, if it has an address.
    pub fn website_of_station(&self, station: &StationView) -> Option<&WebsiteView> {
        self.websites.iter().find(|w| {
            !w.is_portal
                && !w.hostname.is_empty()
                && !w.hostname.starts_with("*.")
                && w.primary_station.as_ref() == Some(&station.key)
        })
    }

    pub fn url_of(&self, website: &WebsiteView) -> String {
        let scheme = if self.listener.tls { "https" } else { "http" };
        match self.listener.port {
            80 | 443 => format!("{scheme}://{}", website.hostname),
            port => format!("{scheme}://{}:{port}", website.hostname),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn website(id: i64, hostname: &str) -> WebsiteView {
        WebsiteView {
            id: WebsiteId::new(id),
            name: format!("site {id}"),
            hostname: hostname.into(),
            page_title: format!("Site {id}"),
            is_portal: false,
            primary_station: None,
            snow_station: None,
            air_quality_station: None,
            units: UnitChoice::from_preset(Preset::Us),
            snow_enabled: false,
            air_quality_enabled: false,
            radar_enabled: false,
            radar_token: String::new(),
            json_api_key: String::new(),
            about_html: String::new(),
        }
    }

    pub(crate) fn station(id: i64, key: &str, at: Option<(f64, f64)>) -> StationView {
        StationView {
            id,
            key: StationKey::new(key),
            name: key.into(),
            device_type: "davis".into(),
            enabled: true,
            latitude: at.map(|p| p.0),
            longitude: at.map(|p| p.1),
            altitude_m: None,
            timezone: None,
        }
    }

    fn listener(port: u16, tls: bool) -> Listener {
        Listener { port, tls }
    }

    fn fixture() -> Directory {
        let station_site = WebsiteView {
            primary_station: Some(StationKey::new("davis")),
            snow_station: Some(StationKey::new("snow")),
            air_quality_station: Some(StationKey::new("air")),
            ..website(1, "backyard.test")
        };
        let portal = WebsiteView {
            is_portal: true,
            ..website(2, "portal.test")
        };
        let mut disabled = station(5, "off", Some((40.0, -105.0)));
        disabled.enabled = false;
        Directory::new(
            vec![station_site, portal],
            vec![
                station(1, "davis", Some((39.7, -105.0))),
                station(2, "snow", None),
                station(3, "air", Some((0.0, 0.0))),
                station(4, "elsewhere", Some((41.0, -104.0))),
                disabled,
            ],
            listener(8080, false),
        )
    }

    fn ids(stations: Vec<&StationView>) -> Vec<i64> {
        stations.into_iter().map(|s| s.id).collect()
    }

    #[test]
    fn a_station_website_sees_exactly_its_three_stations() {
        let d = fixture();
        let site = d.website_for_host("backyard.test").expect("a website");
        assert_eq!(ids(d.in_scope(site)), vec![1, 2, 3]);
    }

    #[test]
    fn a_portal_sees_every_located_station_disabled_ones_included() {
        let d = fixture();
        let portal = d.website_for_host("portal.test").expect("a website");
        assert_eq!(ids(d.in_scope(portal)), vec![1, 4, 5]);
    }

    #[test]
    fn a_station_outside_the_scope_is_none() {
        let d = fixture();
        let site = d.website_for_host("backyard.test").expect("a website");
        assert!(d.station_in_scope(site, 4).is_none());
        assert!(d.station_in_scope(site, 99).is_none());
        assert_eq!(d.station_in_scope(site, 2).map(|s| s.id), Some(2));
    }

    #[test]
    fn an_unmatched_host_gets_the_default_website() {
        let d = fixture();
        assert_eq!(
            d.website_for_host("nobody.test").map(|w| w.id),
            Some(WebsiteId::new(1))
        );
        assert!(Directory::new(Vec::new(), Vec::new(), listener(80, false))
            .website_for_host("x")
            .is_none());
    }

    #[test]
    fn a_url_names_the_port_unless_it_is_the_schemes_own() {
        let site = website(1, "backyard.test");
        let at = |port, tls| Directory::new(Vec::new(), Vec::new(), listener(port, tls));
        assert_eq!(at(80, false).url_of(&site), "http://backyard.test");
        assert_eq!(at(443, true).url_of(&site), "https://backyard.test");
        assert_eq!(at(8080, false).url_of(&site), "http://backyard.test:8080");
    }

    #[test]
    fn only_a_station_website_with_an_address_is_a_stations_website() {
        let d = fixture();
        let davis = &d.stations()[0];
        assert_eq!(
            d.website_of_station(davis).map(|w| w.id),
            Some(WebsiteId::new(1))
        );
        assert!(d.website_of_station(&d.stations()[3]).is_none());
    }

    #[test]
    fn stored_units_resolve_and_a_bad_override_is_ignored() {
        let choice = units_from("metric", &[("speed", Some("kn")), ("rain", None)]);
        assert_eq!(choice.speed, "kn");
        assert_eq!(choice.rain, "mm");
        let kept = units_from("metric", &[("speed", Some("degC"))]);
        assert_eq!(kept.speed, "km/h");
        assert_eq!(units_from("nonsense", &[]).preset, Preset::Us);
    }
}
