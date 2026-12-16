//! The units a value is served in: five presets, a per-quantity choice on top of one, and
//! conversion from a metric's stored unit driven by the registry's tables.
//!
//! A value is converted first and rounded after: to the metric's own `decimals` when the
//! registry gives it one, else to the served unit's.

use std::fmt;

use crate::generated::units::{
    Quantity, QuantityInfo, Unit, UnitInfo, CONVERSIONS, DERIVED, QUANTITIES, UNIT_INFO,
};
use crate::METRICS;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Preset {
    Us,
    Metric,
    Uk,
    Canada,
    MetricMs,
}

impl Preset {
    pub const ALL: &'static [Preset] = &[
        Preset::Us,
        Preset::Metric,
        Preset::Uk,
        Preset::Canada,
        Preset::MetricMs,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Preset::Us => "us",
            Preset::Metric => "metric",
            Preset::Uk => "uk",
            Preset::Canada => "canada",
            Preset::MetricMs => "metric_ms",
        }
    }

    pub fn from_code(code: &str) -> Option<Preset> {
        Preset::ALL.iter().copied().find(|p| p.code() == code)
    }

    /// [`Preset::from_code`], with an error a person can act on.
    pub fn parse(code: &str) -> Result<Preset, UnitError> {
        Preset::from_code(code).ok_or_else(|| UnitError::UnknownPreset(code.to_owned()))
    }

    pub fn choice(self) -> UnitChoice {
        let (temperature, speed, pressure, rain, snow, distance) = match self {
            Preset::Us => ("degF", "mph", "inHg", "in", "in", "mi"),
            Preset::Metric => ("degC", "km/h", "hPa", "mm", "cm", "km"),
            Preset::Uk => ("degC", "mph", "hPa", "mm", "cm", "mi"),
            Preset::Canada => ("degC", "km/h", "kPa", "mm", "cm", "km"),
            Preset::MetricMs => ("degC", "m/s", "hPa", "mm", "cm", "km"),
        };
        UnitChoice {
            preset: self,
            temperature,
            speed,
            pressure,
            rain,
            snow,
            distance,
        }
    }
}

/// The unit code chosen for each quantity. Every code is one of its quantity's
/// `QuantityInfo::choices`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct UnitChoice {
    /// The preset the choice started from; it alone decides altitude.
    pub preset: Preset,
    pub temperature: &'static str,
    pub speed: &'static str,
    pub pressure: &'static str,
    pub rain: &'static str,
    pub snow: &'static str,
    pub distance: &'static str,
}

impl UnitChoice {
    pub fn from_preset(preset: Preset) -> UnitChoice {
        preset.choice()
    }

    /// This choice with `quantity` (a registry quantity name, e.g. `speed`) set to `code`.
    pub fn with(mut self, quantity: &str, code: &str) -> Result<UnitChoice, UnitError> {
        let info = QUANTITIES
            .iter()
            .find(|q| q.name == quantity)
            .ok_or_else(|| UnitError::UnknownQuantity(quantity.to_owned()))?;
        let code = info
            .choices
            .iter()
            .copied()
            .find(|c| *c == code)
            .ok_or_else(|| UnitError::NotAChoice {
                quantity: info.name,
                code: code.to_owned(),
                choices: info.choices,
            })?;
        *self.slot(info.quantity) = code;
        Ok(self)
    }

    pub fn for_quantity(&self, quantity: Quantity) -> &'static str {
        match quantity {
            Quantity::Temperature => self.temperature,
            Quantity::Speed => self.speed,
            Quantity::Pressure => self.pressure,
            Quantity::Rain => self.rain,
            Quantity::Snow => self.snow,
            Quantity::Distance => self.distance,
        }
    }

    fn slot(&mut self, quantity: Quantity) -> &mut &'static str {
        match quantity {
            Quantity::Temperature => &mut self.temperature,
            Quantity::Speed => &mut self.speed,
            Quantity::Pressure => &mut self.pressure,
            Quantity::Rain => &mut self.rain,
            Quantity::Snow => &mut self.snow,
            Quantity::Distance => &mut self.distance,
        }
    }

    /// A stable text form for cache keys and ETags:
    /// `metric;temperature=degC;speed=km/h;pressure=hPa;rain=mm;snow=cm;distance=km`.
    pub fn key(&self) -> String {
        let mut key = self.preset.code().to_owned();
        for q in &QUANTITIES {
            key.push(';');
            key.push_str(q.name);
            key.push('=');
            key.push_str(self.for_quantity(q.quantity));
        }
        key
    }

    /// The unit a value stored in `stored` is served in. With no quantity it stays as stored.
    pub fn target(&self, stored: Unit, quantity: Option<Quantity>) -> Unit {
        let Some(quantity) = quantity else {
            return stored;
        };
        let code = self.for_quantity(quantity);
        if stored.info().choice == Some(code) {
            return stored;
        }
        CONVERSIONS
            .iter()
            .find(|c| c.from == stored && c.to.info().choice == Some(code))
            .map_or(stored, |c| c.to)
    }

    /// `v`, stored in `stored`, in the chosen unit and rounded to `decimals` (the metric's
    /// own) or else to the served unit's.
    pub fn convert(
        &self,
        stored: Unit,
        quantity: Option<Quantity>,
        decimals: Option<u8>,
        v: f64,
    ) -> (Unit, f64) {
        let target = self.target(stored, quantity);
        (target, convert_between(stored, target, decimals, v))
    }

    /// [`UnitChoice::convert`] for a stored or derived metric named `key`. `None` for a
    /// name the registry does not have.
    pub fn convert_metric(&self, key: &str, v: f64) -> Option<(Unit, f64)> {
        if let Some(m) = METRICS.iter().find(|m| m.name == key) {
            let stored = Unit::from_code(m.unit)?;
            return Some(self.convert(stored, m.quantity, m.decimals, v));
        }
        DERIVED
            .iter()
            .find(|d| d.name == key)
            .map(|d| self.convert(d.unit, d.quantity, d.decimals, v))
    }

    /// A station's altitude: feet for the `us` preset, metres otherwise, whole numbers.
    pub fn altitude(&self, metres: f64) -> (Unit, f64) {
        let target = if self.preset == Preset::Us {
            Unit::Ft
        } else {
            Unit::M
        };
        (target, convert_between(Unit::M, target, None, metres))
    }
}

fn convert_between(from: Unit, to: Unit, decimals: Option<u8>, v: f64) -> f64 {
    let v = CONVERSIONS
        .iter()
        .find(|c| c.from == from && c.to == to)
        .map_or(v, |c| v * c.scale + c.offset);
    match decimals.or(to.info().decimals) {
        Some(d) => round(v, d),
        None => v,
    }
}

/// `v` to `decimals` places. A result of zero is never `-0`.
pub fn round(v: f64, decimals: u8) -> f64 {
    let p = 10f64.powi(i32::from(decimals));
    (v * p).round() / p + 0.0
}

impl Unit {
    pub fn info(self) -> &'static UnitInfo {
        &UNIT_INFO[self as usize]
    }

    /// The registry name, which is also the code a response's `units` carries.
    pub fn code(self) -> &'static str {
        self.info().name
    }

    pub fn label(self) -> &'static str {
        self.info().label
    }

    pub fn from_code(code: &str) -> Option<Unit> {
        UNIT_INFO.iter().find(|u| u.name == code).map(|u| u.unit)
    }
}

impl Quantity {
    pub fn info(self) -> &'static QuantityInfo {
        &QUANTITIES[self as usize]
    }

    pub fn code(self) -> &'static str {
        self.info().name
    }

    pub fn from_code(code: &str) -> Option<Quantity> {
        QUANTITIES
            .iter()
            .find(|q| q.name == code)
            .map(|q| q.quantity)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum UnitError {
    UnknownPreset(String),
    UnknownQuantity(String),
    NotAChoice {
        quantity: &'static str,
        code: String,
        choices: &'static [&'static str],
    },
}

impl fmt::Display for UnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnitError::UnknownPreset(code) => {
                let codes: Vec<&str> = Preset::ALL.iter().map(|p| p.code()).collect();
                write!(
                    f,
                    "There is no unit preset called '{code}'. Use one of: {}.",
                    codes.join(", ")
                )
            }
            UnitError::UnknownQuantity(name) => {
                let names: Vec<&str> = QUANTITIES.iter().map(|q| q.name).collect();
                write!(
                    f,
                    "There is no unit quantity called '{name}'. Use one of: {}.",
                    names.join(", ")
                )
            }
            UnitError::NotAChoice {
                quantity,
                code,
                choices,
            } => write!(
                f,
                "{quantity} cannot be {code}. Use one of: {}.",
                choices.join(", ")
            ),
        }
    }
}

impl std::error::Error for UnitError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_matches_the_spec_table() {
        let m = Preset::Metric.choice();
        assert_eq!(
            (
                m.temperature,
                m.speed,
                m.pressure,
                m.rain,
                m.snow,
                m.distance
            ),
            ("degC", "km/h", "hPa", "mm", "cm", "km")
        );
        let uk = Preset::Uk.choice();
        assert_eq!((uk.speed, uk.distance), ("mph", "mi"));
        let ca = Preset::Canada.choice();
        assert_eq!(ca.pressure, "kPa");
        assert_eq!(Preset::MetricMs.choice().speed, "m/s");
        assert_eq!(Preset::Us.choice().snow, "in");
    }

    #[test]
    fn every_preset_code_is_a_choice_of_its_quantity() {
        for p in Preset::ALL {
            let c = p.choice();
            for q in &QUANTITIES {
                assert!(
                    q.choices.contains(&c.for_quantity(q.quantity)),
                    "{p:?} {}",
                    q.name
                );
            }
        }
    }

    #[test]
    fn an_override_replaces_one_quantity() {
        let c = UnitChoice::from_preset(Preset::Metric)
            .with("speed", "kn")
            .expect("valid");
        assert_eq!(c.speed, "kn");
        assert_eq!(c.temperature, "degC");
    }

    #[test]
    fn a_unit_that_does_not_fit_the_quantity_is_refused() {
        let e = UnitChoice::from_preset(Preset::Us)
            .with("speed", "degC")
            .expect_err("wrong quantity");
        assert_eq!(
            e.to_string(),
            "speed cannot be degC. Use one of: mph, km/h, m/s, kn."
        );
    }

    #[test]
    fn unknown_names_are_refused_in_words() {
        assert_eq!(
            Preset::parse("imperial")
                .expect_err("no such preset")
                .to_string(),
            "There is no unit preset called 'imperial'. Use one of: us, metric, uk, canada, \
             metric_ms."
        );
        assert_eq!(
            UnitChoice::from_preset(Preset::Us)
                .with("wind", "kn")
                .expect_err("no such quantity")
                .to_string(),
            "There is no unit quantity called 'wind'. Use one of: temperature, speed, \
             pressure, rain, snow, distance."
        );
    }

    #[test]
    fn conversions_land_on_known_values() {
        let c = UnitChoice::from_preset(Preset::Metric);
        assert_eq!(c.convert_metric("out_temp", 32.0), Some((Unit::DegC, 0.0)));
        assert_eq!(
            c.convert_metric("out_temp", 212.0),
            Some((Unit::DegC, 100.0))
        );
        assert_eq!(
            c.convert_metric("wind_speed", 10.0),
            Some((Unit::KmPerH, 16.1))
        );
        assert_eq!(
            c.convert_metric("barometer", 29.92),
            Some((Unit::HPa, 1013.2))
        );
        assert_eq!(c.convert_metric("day_rain", 1.0), Some((Unit::Mm, 25.4)));
        assert_eq!(
            c.convert_metric("rain_rate", 0.5),
            Some((Unit::MmPerHour, 12.7))
        );
        assert_eq!(
            c.convert_metric("snow_depth", 254.0),
            Some((Unit::Cm, 25.4))
        );
        assert_eq!(
            c.convert_metric("snow_distance", 1200.0),
            Some((Unit::Mm, 1200.0))
        );
        assert_eq!(
            c.convert_metric("gdd", 18.0),
            Some((Unit::DegreeDaysC, 10.0))
        );
        assert_eq!(
            c.convert_metric("out_humidity", 55.0),
            Some((Unit::Percent, 55.0))
        );
        assert_eq!(
            UnitChoice::from_preset(Preset::Us).convert_metric("snow_depth", 254.0),
            Some((Unit::In, 10.0))
        );
        assert_eq!(c.convert_metric("no_such_metric", 1.0), None);
    }

    #[test]
    fn rounding_follows_the_metric_after_conversion() {
        let c = UnitChoice::from_preset(Preset::Us);
        assert_eq!(
            c.convert_metric("barometer", 29.9234),
            Some((Unit::InHg, 29.92))
        );
        // The metric's own decimals win over the served unit's.
        assert_eq!(
            c.convert(Unit::DegF, Some(Quantity::Temperature), Some(0), 70.46)
                .1,
            70.0
        );
        assert_eq!(
            c.convert(Unit::DegF, Some(Quantity::Temperature), None, 70.46)
                .1,
            70.5
        );
    }

    #[test]
    fn a_rounded_zero_is_not_negative() {
        assert!(round(-0.001, 1).is_sign_positive());
    }

    #[test]
    fn altitude_is_feet_only_for_us() {
        assert_eq!(
            UnitChoice::from_preset(Preset::Us).altitude(1600.0),
            (Unit::Ft, 5249.0)
        );
        assert_eq!(
            UnitChoice::from_preset(Preset::Uk).altitude(1600.0),
            (Unit::M, 1600.0)
        );
    }

    #[test]
    fn every_stored_and_derived_metric_with_a_quantity_converts_under_every_choice() {
        let metrics = METRICS
            .iter()
            .map(|m| (m.name, m.quantity))
            .chain(DERIVED.iter().map(|d| (d.name, d.quantity)));
        let with_quantity: Vec<_> = metrics
            .filter_map(|(name, q)| q.map(|q| (name, q)))
            .collect();
        for q in &QUANTITIES {
            for code in q.choices {
                let c = UnitChoice::from_preset(Preset::Us)
                    .with(q.name, code)
                    .expect("a listed choice");
                for (name, _) in with_quantity.iter().filter(|(_, mq)| *mq == q.quantity) {
                    let (unit, _) = c.convert_metric(name, 1.0).expect("a registry metric");
                    assert_eq!(
                        unit.info().choice,
                        Some(*code),
                        "{name} as {}={code}",
                        q.name
                    );
                }
            }
        }
    }

    #[test]
    fn codes_round_trip() {
        for p in Preset::ALL {
            assert_eq!(Preset::from_code(p.code()), Some(*p));
        }
        for u in &UNIT_INFO {
            assert_eq!(Unit::from_code(u.name), Some(u.unit));
            assert_eq!(u.unit.code(), u.name);
        }
        for q in &QUANTITIES {
            assert_eq!(Quantity::from_code(q.name), Some(q.quantity));
            assert_eq!(q.quantity.code(), q.name);
        }
    }

    #[test]
    fn the_key_names_every_quantity() {
        let c = UnitChoice::from_preset(Preset::Metric)
            .with("speed", "kn")
            .expect("valid");
        assert_eq!(
            c.key(),
            "metric;temperature=degC;speed=kn;pressure=hPa;rain=mm;snow=cm;distance=km"
        );
    }
}
