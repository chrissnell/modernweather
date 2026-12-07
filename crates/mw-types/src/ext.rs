//! Hand-written additions to the generated [`Reading`].

use crate::{MetricKey, Reading, METRICS};

/// A value removed from a reading: outside its metric's believable range, or not a
/// finite number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Implausible {
    pub key: MetricKey,
    /// The registry key, for logs and metric labels.
    pub name: &'static str,
    pub value: f64,
    /// `None` when the value was dropped only for being non-finite.
    pub range: Option<(f64, f64)>,
}

impl Reading {
    /// Every value this reading carries that is not believable. Reads only.
    #[must_use]
    pub fn implausible(&self) -> Vec<Implausible> {
        METRICS
            .iter()
            .filter_map(|m| {
                let value = self.get(m.key)?;
                let believable = value.is_finite()
                    && m.range.is_none_or(|(lo, hi)| (lo..=hi).contains(&value));
                (!believable).then_some(Implausible {
                    key: m.key,
                    name: m.name,
                    value,
                    range: m.range,
                })
            })
            .collect()
    }

    /// Remove every value [`Reading::implausible`] finds, and say which.
    pub fn drop_implausible(&mut self) -> Vec<Implausible> {
        let found = self.implausible();
        for i in &found {
            self.clear(i.key);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use crate::{MetricKey, Reading};

    #[test]
    fn a_value_outside_its_range_is_dropped_and_the_rest_kept() {
        // A BaroVUE answering 0 hPa, plus the program's altitude correction.
        let mut r = Reading {
            barometer: Some(6.148),
            out_temp: Some(26.3),
            out_humidity: Some(100.0),
            ..Reading::default()
        };
        let dropped = r.drop_implausible();
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].key, MetricKey::Barometer);
        assert_eq!(dropped[0].range, Some((25.0, 32.5)));
        assert_eq!(r.barometer, None);
        assert_eq!(r.out_temp, Some(26.3));
        assert_eq!(r.out_humidity, Some(100.0));
    }

    #[test]
    fn a_non_finite_value_is_dropped_even_without_a_range() {
        let mut r = Reading {
            extra_float1: Some(f32::NAN),
            out_temp: Some(f32::INFINITY),
            ..Reading::default()
        };
        assert_eq!(r.drop_implausible().len(), 2);
        assert_eq!(r.extra_float1, None);
        assert_eq!(r.out_temp, None);
    }

    #[test]
    fn a_metric_range_overrides_its_unit() {
        // Station pressure at 1,900 m: below the sea-level range, inside its own.
        let mut r = Reading {
            barom_abs_in: Some(24.1),
            barometer: Some(24.1),
            ..Reading::default()
        };
        let keys: Vec<_> = r.drop_implausible().iter().map(|d| d.key).collect();
        assert_eq!(keys, vec![MetricKey::Barometer]);
        assert_eq!(r.barom_abs_in, Some(24.1));
    }

    #[test]
    fn the_ends_of_a_range_are_believable() {
        let mut r = Reading {
            out_humidity: Some(100.0),
            wind_speed: Some(0.0),
            ..Reading::default()
        };
        assert!(r.drop_implausible().is_empty());
    }

    #[test]
    fn looking_without_dropping_changes_nothing() {
        let r = Reading {
            barometer: Some(6.1),
            ..Reading::default()
        };
        assert_eq!(r.implausible().len(), 1);
        assert_eq!(r.barometer, Some(6.1));
    }
}
