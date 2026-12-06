//! One station's running state between ticks: the latest reading, the gust since the last
//! tick, today's high, low and peak gust, and when the station last spoke.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use mw_component::{LocalTime, Zone};
use mw_types::{MetricKey, Reading, METRICS};

/// The station's calendar date at `at`: in its own zone (service-architecture Decision 24),
/// or UTC for a station with none.
pub fn local_date(zone: Option<Zone>, at: DateTime<Utc>) -> NaiveDate {
    zone.map_or_else(|| at.date_naive(), |z| z.date_of(at))
}

/// The instant the station's current day began.
pub fn start_of_day(zone: Option<Zone>, now: DateTime<Utc>) -> DateTime<Utc> {
    match zone {
        Some(z) => z.at(z.date_of(now), LocalTime::MIDNIGHT).unwrap_or(now),
        None => now
            .date_naive()
            .and_hms_opt(0, 0, 0)
            .map_or(now, |t| t.and_utc()),
    }
}

/// What one tick sends for a station.
#[derive(Debug, Clone, Default)]
pub struct Tick {
    /// The newest reading.
    pub latest: Option<Arc<Reading>>,
    /// The highest wind speed since the previous tick, else the latest wind speed.
    pub gust: Option<f64>,
    /// Today's high temperature.
    pub high: Option<f64>,
    /// Today's low temperature.
    pub low: Option<f64>,
    /// Today's peak gust.
    pub gust_today: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Day {
    date: NaiveDate,
    high: Option<f64>,
    low: Option<f64>,
    gust: Option<f64>,
}

impl Day {
    fn new(date: NaiveDate) -> Self {
        Self {
            date,
            high: None,
            low: None,
            gust: None,
        }
    }
}

/// One station's running state.
#[derive(Debug, Default)]
pub struct StationBoard {
    seen: BTreeSet<&'static str>,
    latest: Option<Arc<Reading>>,
    last_reading_at: Option<DateTime<Utc>>,
    gust: Option<f64>,
    day: Option<Day>,
}

fn higher(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

fn lower(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

impl StationBoard {
    /// Take in one reading. `received_at` decides staleness; the reading's own `time`
    /// decides which day it belongs to, unless that is later than `received_at`: a station
    /// clock running fast must not start tomorrow early.
    pub fn fold(&mut self, reading: &Arc<Reading>, received_at: DateTime<Utc>, zone: Option<Zone>) {
        self.note_metrics(reading);
        let wind = reading.get(MetricKey::WindSpeed);
        self.gust = higher(self.gust, wind);
        if let Some(day) = self.day_for(local_date(zone, reading.time.min(received_at))) {
            let temp = reading.get(MetricKey::OutTemp);
            day.high = higher(day.high, temp);
            day.low = lower(day.low, temp);
            day.gust = higher(day.gust, wind);
        }
        if self.latest.as_ref().is_none_or(|l| l.time <= reading.time) {
            self.latest = Some(Arc::clone(reading));
        }
        self.last_reading_at = higher_time(self.last_reading_at, received_at);
    }

    /// Start from the station's most recent stored reading.
    pub fn seed_latest(&mut self, reading: Reading) {
        if self.latest.is_some() {
            return;
        }
        let reading = Arc::new(reading);
        self.note_metrics(&reading);
        self.last_reading_at = higher_time(self.last_reading_at, reading.time);
        self.latest = Some(reading);
    }

    /// Start today's figures from what the database already holds for today.
    pub fn seed_today(
        &mut self,
        date: NaiveDate,
        high: Option<f64>,
        low: Option<f64>,
        gust: Option<f64>,
    ) {
        if let Some(day) = self.day_for(date) {
            day.high = higher(day.high, high);
            day.low = lower(day.low, low);
            day.gust = higher(day.gust, gust);
        }
    }

    /// What to send now. Resets the gust, and rolls the day over at local midnight even if
    /// no reading has arrived since.
    pub fn take_tick(&mut self, now: DateTime<Utc>, zone: Option<Zone>) -> Tick {
        let today = local_date(zone, now);
        if self.day.is_some_and(|d| d.date < today) {
            self.day = Some(Day::new(today));
        }
        let day = self.day.filter(|d| d.date == today);
        let wind_now = self
            .latest
            .as_ref()
            .and_then(|r| r.get(MetricKey::WindSpeed));
        Tick {
            latest: self.latest.clone(),
            gust: self.gust.take().or(wind_now),
            high: day.and_then(|d| d.high),
            low: day.and_then(|d| d.low),
            gust_today: day.and_then(|d| d.gust),
        }
    }

    /// Registry keys this station has reported a value for. Never shrinks.
    pub fn seen(&self) -> &BTreeSet<&'static str> {
        &self.seen
    }

    /// Whether the station has been silent for longer than `stale_after`.
    pub fn is_stale(&self, now: DateTime<Utc>, stale_after: Duration) -> bool {
        let limit = chrono::Duration::from_std(stale_after).unwrap_or(chrono::Duration::MAX);
        self.last_reading_at.is_none_or(|at| now - at > limit)
    }

    fn note_metrics(&mut self, reading: &Reading) {
        for meta in METRICS.iter() {
            if reading.get(meta.key).is_some() {
                self.seen.insert(meta.name);
            }
        }
    }

    /// Today's figures for a reading dated `date`: a later date starts a new day, an
    /// earlier one is a late reading and touches nothing.
    fn day_for(&mut self, date: NaiveDate) -> Option<&mut Day> {
        match self.day {
            Some(d) if d.date > date => return None,
            Some(d) if d.date == date => {}
            _ => self.day = Some(Day::new(date)),
        }
        self.day.as_mut()
    }
}

fn higher_time(a: Option<DateTime<Utc>>, b: DateTime<Utc>) -> Option<DateTime<Utc>> {
    Some(a.map_or(b, |a| a.max(b)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use mw_types::Reading;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0)
            .single()
            .expect("valid instant")
    }

    fn reading(time: DateTime<Utc>, temp: Option<f32>, wind: Option<f32>) -> Arc<Reading> {
        Arc::new(Reading {
            time,
            out_temp: temp,
            wind_speed: wind,
            ..Reading::default()
        })
    }

    fn denver() -> Option<Zone> {
        Some(Zone::new("America/Denver").expect("a zone"))
    }

    #[test]
    fn gust_is_the_highest_wind_since_the_last_tick_and_resets() {
        let mut b = StationBoard::default();
        let t = at(2026, 6, 1, 12, 0);
        for (i, w) in [6.0, 18.0, 9.0].into_iter().enumerate() {
            let when = t + chrono::Duration::seconds(i64::try_from(i).expect("small"));
            b.fold(&reading(when, None, Some(w)), when, None);
        }
        assert_eq!(b.take_tick(t, None).gust, Some(18.0));
        // Nothing new since: the gust falls back to the latest wind speed, not the old max.
        assert_eq!(b.take_tick(t, None).gust, Some(9.0));
    }

    #[test]
    fn daily_figures_reset_at_local_midnight_across_a_dst_change() {
        // America/Denver moves to MDT at 2026-03-08 09:00 UTC.
        let mut b = StationBoard::default();
        let z = denver();
        // 23:30 MST on the 7th.
        b.fold(
            &reading(at(2026, 3, 8, 6, 30), Some(30.0), Some(5.0)),
            at(2026, 3, 8, 6, 30),
            z,
        );
        // 00:30 MST on the 8th: a new day.
        b.fold(
            &reading(at(2026, 3, 8, 7, 30), Some(40.0), Some(7.0)),
            at(2026, 3, 8, 7, 30),
            z,
        );
        // 23:30 MDT on the 8th: still the 8th, although it is 05:30 UTC on the 9th.
        b.fold(
            &reading(at(2026, 3, 9, 5, 30), Some(50.0), Some(3.0)),
            at(2026, 3, 9, 5, 30),
            z,
        );
        let tick = b.take_tick(at(2026, 3, 9, 5, 45), z);
        assert_eq!(
            (tick.high, tick.low, tick.gust_today),
            (Some(50.0), Some(40.0), Some(7.0))
        );
        // 00:30 MDT on the 9th is 06:30 UTC; a fixed MST offset would still say the 8th.
        let tick = b.take_tick(at(2026, 3, 9, 6, 30), z);
        assert_eq!((tick.high, tick.low, tick.gust_today), (None, None, None));
    }

    #[test]
    fn a_late_reading_from_yesterday_does_not_touch_today() {
        let mut b = StationBoard::default();
        b.fold(
            &reading(at(2026, 6, 2, 12, 0), Some(70.0), None),
            at(2026, 6, 2, 12, 0),
            None,
        );
        b.fold(
            &reading(at(2026, 6, 1, 23, 0), Some(90.0), None),
            at(2026, 6, 2, 12, 1),
            None,
        );
        let tick = b.take_tick(at(2026, 6, 2, 12, 2), None);
        assert_eq!(tick.high, Some(70.0));
        let latest = tick.latest.expect("a reading");
        assert_eq!(
            latest.out_temp,
            Some(70.0),
            "an older reading is not the latest"
        );
    }

    #[test]
    fn a_reading_from_a_fast_station_clock_counts_for_today() {
        let mut b = StationBoard::default();
        let received = at(2026, 6, 1, 23, 50);
        b.fold(&reading(received, Some(70.0), None), received, None);
        // The station's clock is 40 minutes fast: it says tomorrow, but it is still today.
        b.fold(
            &reading(at(2026, 6, 2, 0, 30), Some(90.0), None),
            received + chrono::Duration::seconds(10),
            None,
        );
        let tick = b.take_tick(at(2026, 6, 1, 23, 55), None);
        assert_eq!((tick.high, tick.low), (Some(90.0), Some(70.0)));
    }

    #[test]
    fn a_station_goes_stale_after_silence_and_back_on_the_next_reading() {
        let mut b = StationBoard::default();
        let t = at(2026, 6, 1, 12, 0);
        let five_min = Duration::from_secs(300);
        assert!(
            b.is_stale(t, five_min),
            "a station that never reported is not online"
        );
        b.fold(&reading(t, Some(1.0), None), t, None);
        assert!(!b.is_stale(t + chrono::Duration::seconds(299), five_min));
        assert!(b.is_stale(t + chrono::Duration::seconds(301), five_min));
        let later = t + chrono::Duration::seconds(400);
        b.fold(&reading(later, Some(1.0), None), later, None);
        assert!(!b.is_stale(later, five_min));
    }

    #[test]
    fn seen_grows_with_each_new_measurement() {
        let mut b = StationBoard::default();
        let t = at(2026, 6, 1, 12, 0);
        b.fold(&reading(t, Some(1.0), None), t, None);
        assert!(b.seen().contains("out_temp"));
        assert!(!b.seen().contains("wind_speed"));
        b.fold(&reading(t, None, Some(3.0)), t, None);
        assert!(b.seen().contains("wind_speed"));
        assert!(b.seen().contains("out_temp"), "seen never shrinks");
    }

    #[test]
    fn seeding_fills_today_and_the_latest_reading() {
        let mut b = StationBoard::default();
        let now = at(2026, 6, 1, 12, 0);
        let stored = Reading {
            time: now - chrono::Duration::minutes(3),
            out_temp: Some(60.0),
            ..Reading::default()
        };
        b.seed_latest(stored);
        b.seed_today(local_date(None, now), Some(72.0), Some(48.0), Some(21.0));
        let tick = b.take_tick(now, None);
        assert_eq!(
            (tick.high, tick.low, tick.gust_today),
            (Some(72.0), Some(48.0), Some(21.0))
        );
        assert!(b.seen().contains("out_temp"));
        assert!(!b.is_stale(now, Duration::from_secs(300)));
    }
}
