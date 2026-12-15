//! Every value v2 serves that no sensor measured, computed in one place.
//!
//! Window totals are read from what `window:rollup` resolved (the same declarations
//! `/latest` reads), snow totals from `snow:*`'s cache row, and dew point and feels-like from
//! the reading itself. No store access: callers hand in what they already hold.

use std::time::Duration;

use mw_component::{Declaration, Resolved, SnowTotals};
use mw_types::{Agg, MetricKey, Reading, Window};

use crate::enrich::{heat_index, wind_chill};

const GUST: Declaration = (
    MetricKey::WindSpeed,
    Window::Rolling(Window::TEN_MINUTES),
    Agg::Max,
);
const RAIN_TODAY: Declaration = (MetricKey::RainIncremental, Window::Day, Agg::Sum);
const RAIN_24H: Declaration = rolling_rain(24);
const RAIN_48H: Declaration = rolling_rain(48);
const RAIN_72H: Declaration = rolling_rain(72);
const RAIN_STORM: Declaration = (MetricKey::RainIncremental, Window::Storm, Agg::Sum);

#[cfg(test)]
const WINDOWS_READ: [Declaration; 6] = [GUST, RAIN_TODAY, RAIN_24H, RAIN_48H, RAIN_72H, RAIN_STORM];

const fn rolling_rain(hours: u64) -> Declaration {
    (
        MetricKey::RainIncremental,
        Window::Rolling(Duration::from_secs(hours * 3600)),
        Agg::Sum,
    )
}

/// `SnowTotals` is inches; the registry stores snow in millimetres.
const MM_PER_INCH: f64 = 25.4;

/// Every value v2 serves that no sensor measured, in the registry's stored units.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Derived {
    pub wind_gust: Option<f64>,
    pub rain_24h: Option<f64>,
    pub rain_48h: Option<f64>,
    pub rain_72h: Option<f64>,
    pub rain_storm_total: Option<f64>,
    pub snow_today: Option<f64>,
    pub snow_24h: Option<f64>,
    pub snow_72h: Option<f64>,
    pub snow_storm_total: Option<f64>,
    pub snow_season_total: Option<f64>,
    pub dew_point: Option<f64>,
    pub feels_like: Option<f64>,
    pub rain_today: Option<f64>,
}

impl Derived {
    /// By registry key; `None` for a key that is not derived.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Option<f64>> {
        Some(match key {
            "wind_gust" => self.wind_gust,
            "rain_24h" => self.rain_24h,
            "rain_48h" => self.rain_48h,
            "rain_72h" => self.rain_72h,
            "rain_storm_total" => self.rain_storm_total,
            "snow_today" => self.snow_today,
            "snow_24h" => self.snow_24h,
            "snow_72h" => self.snow_72h,
            "snow_storm_total" => self.snow_storm_total,
            "snow_season_total" => self.snow_season_total,
            "dew_point" => self.dew_point,
            "feels_like" => self.feels_like,
            "rain_today" => self.rain_today,
            _ => return None,
        })
    }
}

/// Compute every derived value for one reading.
///
/// `windows` should be resolved against [`crate::snapshot::WINDOWS`]; a declaration it
/// does not hold reads as `None`. `snow` is `None` for a station with no snow totals.
#[must_use]
pub fn derive(reading: &Reading, windows: &Resolved, snow: Option<&SnowTotals>) -> Derived {
    let window = |d: Declaration| windows.value(d).ok().flatten();
    let mm = |inches: f32| f64::from(inches) * MM_PER_INCH;
    Derived {
        wind_gust: window(GUST),
        rain_24h: window(RAIN_24H),
        rain_48h: window(RAIN_48H),
        rain_72h: window(RAIN_72H),
        rain_storm_total: window(RAIN_STORM),
        snow_today: snow.map(|s| mm(s.today)),
        snow_24h: snow.map(|s| mm(s.last24)),
        snow_72h: snow.map(|s| mm(s.last72)),
        snow_storm_total: snow.map(|s| mm(s.storm)),
        snow_season_total: snow.map(|s| mm(s.season)),
        dew_point: dew_point(reading.out_temp, reading.out_humidity),
        feels_like: feels_like(reading.out_temp, reading.out_humidity, reading.wind_speed),
        rain_today: window(RAIN_TODAY),
    }
}

/// Magnus formula, whose constants are for °C: in °F, out °F.
fn dew_point(temp_f: Option<f32>, humidity: Option<f32>) -> Option<f64> {
    let (t_f, h) = (f64::from(temp_f?), f64::from(humidity?));
    if h.is_nan() || h <= 0.0 || !t_f.is_finite() {
        return None;
    }
    let (a, b) = (17.27, 237.7);
    let t_c = (t_f - 32.0) * 5.0 / 9.0;
    let alpha = a * t_c / (b + t_c) + (h / 100.0).ln();
    let dp_c = b * alpha / (a - alpha);
    Some(dp_c * 9.0 / 5.0 + 32.0)
}

/// The website's precedence: heat index, else wind chill, else the air temperature.
fn feels_like(temp_f: Option<f32>, humidity: Option<f32>, wind_mph: Option<f32>) -> Option<f64> {
    let t = temp_f?;
    let felt = humidity
        .and_then(|h| heat_index(t, h))
        .or_else(|| wind_mph.and_then(|w| wind_chill(t, w)))
        .unwrap_or(t);
    Some(f64::from(felt))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enrich::{heat_index, wind_chill};
    use chrono::Utc;
    use mw_component::{Resolved, SnowTotals};
    use mw_types::Reading;

    fn reading(t: Option<f32>, h: Option<f32>, w: Option<f32>) -> Reading {
        Reading {
            out_temp: t,
            out_humidity: h,
            wind_speed: w,
            ..Reading::default()
        }
    }

    fn none() -> Resolved {
        Resolved::new(Utc::now(), [])
    }

    fn feels(t: f32, h: f32, w: f32) -> Option<f64> {
        derive(&reading(Some(t), Some(h), Some(w)), &none(), None).feels_like
    }

    #[test]
    fn dew_point_is_computed_in_celsius_and_returned_in_fahrenheit() {
        let d = derive(&reading(Some(68.0), Some(50.0), None), &none(), None);
        assert!((d.dew_point.expect("both inputs") - 48.7).abs() < 0.1);
    }

    #[test]
    fn dew_point_needs_both_inputs() {
        assert_eq!(
            derive(&reading(Some(68.0), None, None), &none(), None).dew_point,
            None
        );
        assert_eq!(
            derive(&reading(None, Some(50.0), None), &none(), None).dew_point,
            None
        );
        assert_eq!(
            derive(&reading(Some(68.0), Some(0.0), None), &none(), None).dew_point,
            None
        );
    }

    /// The website's `calculateDewPoint`, fed °C as its constants require.
    #[test]
    fn dew_point_matches_the_website_formula_given_celsius() {
        let js = |t: f64, h: f64| {
            let (a, b) = (17.27, 237.7);
            let alpha = (a * t) / (b + t) + (h / 100.0).ln();
            (b * alpha) / (a - alpha)
        };
        for (t_f, h) in [
            (68.0_f32, 50.0_f32),
            (32.0, 90.0),
            (95.0, 20.0),
            (-4.0, 70.0),
        ] {
            let d = derive(&reading(Some(t_f), Some(h), None), &none(), None);
            let t_c = (f64::from(t_f) - 32.0) * 5.0 / 9.0;
            let want = js(t_c, f64::from(h)) * 9.0 / 5.0 + 32.0;
            assert!((d.dew_point.expect("both inputs") - want).abs() < 1e-9);
        }
    }

    #[test]
    fn feels_like_is_heat_index_then_wind_chill_then_temperature() {
        assert_eq!(
            feels(90.0, 60.0, 0.0),
            heat_index(90.0, 60.0).map(f64::from)
        );
        assert_eq!(
            feels(30.0, 60.0, 15.0),
            wind_chill(30.0, 15.0).map(f64::from)
        );
        assert_eq!(feels(65.0, 60.0, 5.0), Some(65.0));
        assert_eq!(
            derive(&reading(None, Some(60.0), Some(10.0)), &none(), None).feels_like,
            None
        );
    }

    #[test]
    fn feels_like_skips_a_formula_whose_input_is_missing() {
        let hot_no_humidity = derive(&reading(Some(90.0), None, Some(10.0)), &none(), None);
        assert_eq!(hot_no_humidity.feels_like, Some(90.0));
        let cold_no_wind = derive(&reading(Some(30.0), Some(60.0), None), &none(), None);
        assert_eq!(cold_no_wind.feels_like, Some(30.0));
    }

    #[test]
    fn every_window_read_here_is_one_the_provider_declares() {
        for d in WINDOWS_READ {
            assert!(crate::snapshot::WINDOWS.contains(&d), "{d:?}");
        }
    }

    #[test]
    fn window_values_are_read_from_the_resolved_windows() {
        let values: Vec<_> = crate::snapshot::WINDOWS
            .iter()
            .enumerate()
            .map(|(i, d)| (*d, Some(i as f64 + 1.0)))
            .collect();
        let d = derive(
            &Reading::default(),
            &Resolved::new(Utc::now(), values),
            None,
        );
        assert_eq!(d.wind_gust, Some(1.0));
        assert_eq!(d.rain_today, Some(3.0));
        assert_eq!(d.rain_24h, Some(6.0));
        assert_eq!(d.rain_48h, Some(7.0));
        assert_eq!(d.rain_72h, Some(8.0));
        assert_eq!(d.rain_storm_total, Some(9.0));

        let empty = derive(&Reading::default(), &none(), None);
        assert_eq!(empty.wind_gust, None);
        assert_eq!(empty.rain_storm_total, None);
    }

    #[test]
    fn snow_totals_are_millimetres() {
        let t = SnowTotals {
            today: 1.0,
            last24: 2.0,
            last72: 3.0,
            storm: 4.0,
            season: 10.0,
            ..Default::default()
        };
        let d = derive(&reading(None, None, None), &none(), Some(&t));
        assert_eq!(d.snow_today, Some(25.4));
        assert_eq!(d.snow_24h, Some(50.8));
        assert_eq!(d.snow_72h, Some(3.0 * 25.4));
        assert_eq!(d.snow_storm_total, Some(4.0 * 25.4));
        assert_eq!(d.snow_season_total, Some(254.0));

        let none_given = derive(&reading(None, None, None), &none(), None);
        assert_eq!(none_given.snow_24h, None);
    }

    #[test]
    fn every_derived_registry_metric_has_a_value_slot() {
        let full = Derived {
            wind_gust: Some(1.0),
            rain_24h: Some(2.0),
            rain_48h: Some(3.0),
            rain_72h: Some(4.0),
            rain_storm_total: Some(5.0),
            snow_today: Some(6.0),
            snow_24h: Some(7.0),
            snow_72h: Some(8.0),
            snow_storm_total: Some(9.0),
            snow_season_total: Some(10.0),
            dew_point: Some(11.0),
            feels_like: Some(12.0),
            rain_today: Some(13.0),
        };
        let mut seen = std::collections::BTreeSet::new();
        for m in &mw_types::DERIVED {
            assert_eq!(Derived::default().get(m.name), Some(None), "{}", m.name);
            let v = full.get(m.name).flatten().expect(m.name);
            assert!(seen.insert(v.to_bits()), "{} shares a slot", m.name);
        }
        assert_eq!(seen.len(), 13);
        assert_eq!(full.get("out_temp"), None);
    }
}
