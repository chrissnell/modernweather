//! Every snowfall total, as a sum over the counted increments.
//!
//! One list feeds all five numbers, so they cannot disagree: the 24-hour total is never
//! more than the 72-hour one, and neither is more than the season's.

use chrono::{DateTime, Duration, Utc};

/// How long without new snow ends a storm.
pub const STORM_GAP_HOURS: i64 = 12;

/// How long after its last snow a storm's total is still shown.
pub const STORM_SHOWN_HOURS: i64 = 24;

/// Millimetres counted at or after `from`. `increments` is ascending by instant.
pub fn since(increments: &[(DateTime<Utc>, f64)], from: DateTime<Utc>) -> f64 {
    increments
        .iter()
        .filter(|&&(at, _)| at >= from)
        .map(|&(_, mm)| mm)
        .sum()
}

/// Millimetres in the most recent storm: the last run of increments with no gap of
/// [`STORM_GAP_HOURS`] or more. Zero once [`STORM_SHOWN_HOURS`] have passed since its last.
pub fn storm(increments: &[(DateTime<Utc>, f64)], now: DateTime<Utc>) -> f64 {
    let Some(&(last, _)) = increments.last() else {
        return 0.0;
    };
    if now - last > Duration::hours(STORM_SHOWN_HOURS) {
        return 0.0;
    }
    let mut total = 0.0;
    let mut next = last;
    for &(at, mm) in increments.iter().rev() {
        if next - at >= Duration::hours(STORM_GAP_HOURS) {
            break;
        }
        total += mm;
        next = at;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hours: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_796_000_000 + hours * 3600, 0).expect("valid")
    }

    #[test]
    fn a_window_sums_what_fell_inside_it() {
        let incs = [(at(0), 50.0), (at(60), 20.0), (at(90), 10.0)];
        assert_eq!(since(&incs, at(96 - 24)), 10.0);
        assert_eq!(since(&incs, at(96 - 72)), 30.0);
        assert_eq!(since(&incs, at(-1)), 80.0);
    }

    #[test]
    fn bursts_six_hours_apart_are_one_storm() {
        let incs = [(at(0), 50.0), (at(6), 20.0)];
        assert_eq!(storm(&incs, at(7)), 70.0);
    }

    #[test]
    fn bursts_thirteen_hours_apart_are_two_storms() {
        let incs = [(at(0), 50.0), (at(13), 20.0)];
        assert_eq!(storm(&incs, at(14)), 20.0);
    }

    #[test]
    fn a_storm_total_clears_a_day_after_the_last_snow() {
        let incs = [(at(0), 50.0)];
        assert_eq!(storm(&incs, at(23)), 50.0);
        assert_eq!(storm(&incs, at(25)), 0.0);
        assert_eq!(storm(&[], at(0)), 0.0);
    }
}
