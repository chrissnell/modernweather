//! Dip filling — the step that keeps a sonic gauge's dip-and-recover from reading as snow.
//!
//! The gauge's depth sags by 0.3" to 2.5" for one to seven hours and comes back, most
//! afternoons, at any temperature (2026-12-06..11: eleven dips, five of them at 22-30 °F).
//! Anything that counts rises counts the recovery. So before the walk runs, every drop that
//! recovers within [`MEMORY_HOURS`] is erased: the series is held at the level it had
//! before the drop.
//!
//! That is a morphological closing with a flat window, and it has the two properties the
//! totals need: a monotone rise or decline is returned unchanged, and at the newest sample
//! it evaluates to the trailing maximum, so a dip still in progress is assumed to recover
//! and its climb back is never counted even provisionally.
//!
//! Temperature is consulted in exactly one case: the depth drops, comes back, and goes on
//! to more than [`GRADUAL_MM`] above where it was. The depth series cannot tell a sensor
//! dip under a storm from melt followed by snow, and the reference thermometer can.

use chrono::{DateTime, Duration, Utc};

use super::threshold::GRADUAL_MM;

/// How long the level before a drop is remembered, in hours.
///
/// The longest dip in the history this was tuned on lasted seven. Longer memory costs
/// accuracy when real snow follows real melt within it.
pub const MEMORY_HOURS: i64 = 8;

/// At or below this during a drop, the drop cannot be melt. °F.
pub const FREEZING_F: f64 = 32.0;

/// Above this during a rise, the rise cannot be snow. °F.
pub const SNOW_MAX_F: f64 = 36.0;

/// How far the filled series must sit above the raw one for a sample to be in a valley.
const VALLEY_MM: f64 = 1.0;

/// One depth sample and the reference temperature at that instant, if there is one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub at: DateTime<Utc>,
    pub depth_mm: f64,
    pub temp_f: Option<f64>,
}

/// One sample after filling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filled {
    pub at: DateTime<Utc>,
    pub depth_mm: f64,
    /// A rise reaching this sample is not snowfall: it was too warm.
    pub not_snow: bool,
}

/// The closing of the depth series: every valley narrower than the memory, filled to the
/// lower of its two shoulders. `points` is ascending by instant.
///
/// Points that are not ascending come back as they were, with nothing filled: both
/// windows below slide forwards only, and there is no closing of a series with no order.
pub fn close(points: &[Point]) -> Vec<f64> {
    let memory = Duration::hours(MEMORY_HOURS);
    let n = points.len();
    if points.windows(2).any(|pair| pair[1].at < pair[0].at) {
        return points.iter().map(|p| p.depth_mm).collect();
    }
    // The highest depth in the memory ending at each sample.
    let mut trailing = Vec::with_capacity(n);
    let mut lo = 0;
    for i in 0..n {
        while points[lo].at < points[i].at - memory {
            lo += 1;
        }
        let high = points[lo..=i]
            .iter()
            .map(|p| p.depth_mm)
            .fold(f64::NEG_INFINITY, f64::max);
        trailing.push(high);
    }
    // The lowest of those over every window that contains the sample.
    let mut out = Vec::with_capacity(n);
    let mut hi = 0;
    for i in 0..n {
        while hi < n && points[hi].at <= points[i].at + memory {
            hi += 1;
        }
        out.push(
            trailing[i..hi]
                .iter()
                .copied()
                .fold(f64::INFINITY, f64::min),
        );
    }
    out
}

/// Fill the dips, then decide each filled valley that is followed by a significant rise.
pub fn fill(points: &[Point]) -> Vec<Filled> {
    let memory = Duration::hours(MEMORY_HOURS);
    let closed = close(points);
    let n = points.len();
    let mut out: Vec<Filled> = points
        .iter()
        .zip(&closed)
        .map(|(p, &depth_mm)| Filled {
            at: p.at,
            depth_mm,
            not_snow: false,
        })
        .collect();
    let mut i = 0;
    while i < n {
        if closed[i] - points[i].depth_mm <= VALLEY_MM {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && closed[i] - points[i].depth_mm > VALLEY_MM {
            i += 1;
        }
        let end = i;
        let bottom = (start..end)
            .min_by(|&a, &b| points[a].depth_mm.total_cmp(&points[b].depth_mm))
            .unwrap_or(start);
        let old_level = closed[bottom];
        let horizon = points[bottom].at + memory;
        let after = || (bottom..n).take_while(|&k| points[k].at <= horizon);
        let Some(cross) = after().find(|&k| points[k].depth_mm >= old_level + GRADUAL_MM) else {
            // Came back and settled near where it was: a sensor dip, and it stays erased.
            continue;
        };
        if points[cross].temp_f.is_some_and(|t| t > SNOW_MAX_F) {
            // Too warm to snow. The valley stays erased and the rise is marked.
            for k in after() {
                if points[k].temp_f.is_some_and(|t| t > SNOW_MAX_F) {
                    out[k].not_snow = true;
                }
            }
            continue;
        }
        let descent: Vec<f64> = (start.saturating_sub(1)..=bottom)
            .filter_map(|k| points[k].temp_f)
            .collect();
        // No thermometer reads as melt: the owner's rule is that a significant rise after
        // a drop counts from the bottom unless something says otherwise.
        let melted =
            descent.is_empty() || descent.iter().sum::<f64>() / descent.len() as f64 > FREEZING_F;
        if melted {
            for k in start..end {
                out[k].depth_mm = points[k].depth_mm;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const IN: f64 = 25.4;

    /// Knots of `(hour, inches, temp_f)`, linearly interpolated to 5-minute points.
    fn series(knots: &[(f64, f64, Option<f64>)]) -> Vec<Point> {
        let at = |hours: f64| {
            DateTime::from_timestamp(1_796_000_000 + (hours * 3600.0).round() as i64, 0)
                .expect("valid")
        };
        let mut out = Vec::new();
        for pair in knots.windows(2) {
            let ((h0, d0, t0), (h1, d1, t1)) = (pair[0], pair[1]);
            let steps = ((h1 - h0) * 12.0) as usize;
            for i in 0..steps {
                let f = i as f64 / steps as f64;
                out.push(Point {
                    at: at(h0 + (h1 - h0) * f),
                    depth_mm: (d0 + (d1 - d0) * f) * IN,
                    temp_f: t0.zip(t1).map(|(a, b)| a + (b - a) * f),
                });
            }
        }
        let (h, d, t) = knots[knots.len() - 1];
        out.push(Point {
            at: at(h),
            depth_mm: d * IN,
            temp_f: t,
        });
        out
    }

    fn depths(filled: &[Filled]) -> Vec<f64> {
        filled.iter().map(|f| f.depth_mm).collect()
    }

    #[test]
    fn a_rise_or_a_decline_is_returned_unchanged() {
        for knots in [
            vec![(0.0, 2.0, None), (10.0, 8.0, None), (20.0, 8.0, None)],
            vec![(0.0, 8.0, None), (30.0, 5.0, None)],
        ] {
            let points = series(&knots);
            let filled = fill(&points);
            // The newest samples are held at the trailing maximum, as a dip in progress
            // would be, so a decline is only settled once the memory has passed.
            let settled = points[points.len() - 1].at - Duration::hours(MEMORY_HOURS);
            for (p, f) in points.iter().zip(&filled) {
                assert!(p.at > settled || (p.depth_mm - f.depth_mm).abs() < 1e-9);
                assert!(f.depth_mm >= p.depth_mm - 1e-9 && !f.not_snow);
            }
        }
    }

    #[test]
    fn a_dip_that_comes_back_is_erased() {
        let points = series(&[
            (0.0, 7.4, None),
            (12.0, 7.4, None),
            (13.0, 6.6, None),
            (14.0, 6.7, None),
            (15.0, 7.4, None),
            (30.0, 7.4, None),
        ]);
        let filled = depths(&fill(&points));
        assert!(
            filled.iter().all(|&d| (d - 7.4 * IN).abs() < 1e-6),
            "{filled:?}"
        );
    }

    #[test]
    fn a_dip_in_progress_holds_the_old_level() {
        let points = series(&[(0.0, 7.4, None), (12.0, 7.4, None), (13.0, 6.6, None)]);
        let filled = depths(&fill(&points));
        assert!((filled[filled.len() - 1] - 7.4 * IN).abs() < 1e-6);
    }

    #[test]
    fn a_drop_that_stays_down_is_real_after_the_memory_runs_out() {
        let points = series(&[(0.0, 8.0, None), (4.0, 7.0, None), (20.0, 7.0, None)]);
        let filled = depths(&fill(&points));
        assert!((filled[filled.len() - 1] - 7.0 * IN).abs() < 1e-6);
    }

    /// The four temperature rows of the spec's rules table, as what the filter leaves at
    /// the bottom of the dip: the raw bottom (count from there) or the old level.
    fn bottom_after(drop_f: Option<f64>, rise_f: Option<f64>) -> (f64, bool) {
        let points = series(&[
            (0.0, 7.4, drop_f),
            (12.0, 7.4, drop_f),
            (13.0, 6.6, drop_f),
            (14.0, 6.7, rise_f),
            (18.0, 9.4, rise_f),
            (30.0, 9.4, rise_f),
        ]);
        let filled = fill(&points);
        let bottom = points
            .iter()
            .position(|p| (p.depth_mm - 6.6 * IN).abs() < 1e-6)
            .expect("the bottom is a sample");
        let vetoed = filled.iter().any(|f| f.not_snow);
        (filled[bottom].depth_mm / IN, vetoed)
    }

    #[test]
    fn a_warm_drop_then_a_cold_rise_is_melt_then_snow() {
        let (bottom, vetoed) = bottom_after(Some(40.0), Some(30.0));
        assert!((bottom - 6.6).abs() < 1e-6 && !vetoed);
    }

    #[test]
    fn a_freezing_drop_then_a_cold_rise_is_a_sensor_dip() {
        let (bottom, vetoed) = bottom_after(Some(25.0), Some(25.0));
        assert!((bottom - 7.4).abs() < 1e-6 && !vetoed);
    }

    #[test]
    fn a_rise_while_too_warm_to_snow_is_marked_not_snow() {
        let (bottom, vetoed) = bottom_after(Some(40.0), Some(40.0));
        assert!((bottom - 7.4).abs() < 1e-6 && vetoed);
    }

    #[test]
    fn with_no_thermometer_a_big_rise_counts_from_the_bottom() {
        let (bottom, vetoed) = bottom_after(None, None);
        assert!((bottom - 6.6).abs() < 1e-6 && !vetoed);
    }

    #[test]
    fn a_bounce_under_the_threshold_leaves_the_dip_erased() {
        let points = series(&[
            (0.0, 7.4, Some(40.0)),
            (12.0, 7.4, Some(40.0)),
            (13.0, 6.6, Some(40.0)),
            (15.0, 7.4, Some(30.0)),
            (17.0, 7.8, Some(30.0)),
            (19.0, 7.5, Some(30.0)),
            (30.0, 7.5, Some(30.0)),
        ]);
        let filled = fill(&points);
        assert!(filled
            .iter()
            .all(|f| f.depth_mm >= 7.4 * IN - 1e-6 && !f.not_snow));
    }

    /// Bare ground, nine hours offline while 94 mm fell, then readings: the gap is longer
    /// than the memory and the rise must survive.
    #[test]
    fn a_gap_in_the_readings_is_not_a_valley() {
        let points = [
            series(&[(0.0, 0.0, None), (1.0, 0.0, None)]),
            series(&[(10.5, 3.7, None), (12.0, 5.0, None)]),
        ]
        .concat();
        let filled = depths(&fill(&points));
        assert!(filled[0].abs() < 1e-9 && (filled[filled.len() - 1] - 5.0 * IN).abs() < 1e-6);
    }

    /// Out of order, the windows would index backwards. The depths come back untouched.
    #[test]
    fn points_out_of_order_are_returned_as_they_were() {
        let mut points = series(&[
            (0.0, 7.4, None),
            (12.0, 7.4, None),
            (13.0, 6.6, None),
            (15.0, 7.4, None),
            (30.0, 7.4, None),
        ]);
        points.swap(3, 200);
        points.reverse();
        let raw: Vec<f64> = points.iter().map(|p| p.depth_mm).collect();
        assert_eq!(close(&points), raw);
        let filled = fill(&points);
        assert_eq!(depths(&filled), raw);
        assert!(filled.iter().all(|f| !f.not_snow));
    }

    /// A series with a little of everything, from a seed: plateaus, dips that recover, slow
    /// and sudden rises, melt, gaps in the readings and a thermometer that comes and goes.
    fn wandering(seed: u64, hours: i64) -> Vec<Point> {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let start = DateTime::from_timestamp(1_796_000_000, 0).expect("valid");
        let mut out = Vec::new();
        let (mut depth, mut slope, mut temp) = (150.0_f64, 0.0_f64, 30.0_f64);
        let (mut left, mut silent) = (0_i64, false);
        for i in 0..hours * 12 {
            if left == 0 {
                left = 1 + (next() * 60.0) as i64;
                silent = next() < 0.08;
                slope = match (next() * 6.0) as u32 {
                    0 => 0.0,
                    1 => 3.0 * next(),
                    2 => -3.0 * next(),
                    3 => 0.2 * next(),
                    4 => -0.2 * next(),
                    _ => {
                        depth += 60.0 * (next() - 0.5);
                        0.0
                    }
                };
                temp = 20.0 + 25.0 * next();
            }
            left -= 1;
            depth = (depth + slope).max(20.0);
            if !silent {
                out.push(Point {
                    at: start + Duration::minutes(5 * i),
                    depth_mm: depth + next(),
                    temp_f: (next() < 0.9).then_some(temp),
                });
            }
        }
        out
    }

    /// **What the stored checkpoint rests on.** A sample's filled depth and its not-snow
    /// mark depend on nothing more than sixteen hours before it and sixteen after, so a
    /// pass that reads from sixteen hours before its checkpoint gets, for every sample
    /// after the checkpoint, what a pass over the whole history gets; and a sample more
    /// than sixteen hours old no longer changes.
    #[test]
    fn a_sample_is_decided_by_sixteen_hours_either_side_of_it() {
        let reach = Duration::hours(2 * MEMORY_HOURS);
        let mut compared = 0;
        let mut filled_differently = 0;
        for seed in 1..=60 {
            let points = wandering(seed, 96);
            let whole = fill(&points);
            filled_differently += points
                .iter()
                .zip(&whole)
                .filter(|(p, f)| f.not_snow || (f.depth_mm - p.depth_mm).abs() > 1.0)
                .count();
            for cut in (20..76).step_by(7) {
                let checkpoint = points[0].at + Duration::hours(cut) + Duration::minutes(2);
                // Resuming: only what is within reach before the checkpoint.
                let tail: Vec<Point> = points
                    .iter()
                    .copied()
                    .filter(|p| p.at >= checkpoint - reach)
                    .collect();
                let resumed = fill(&tail);
                let after = |f: &&Filled| f.at > checkpoint;
                let expected: Vec<&Filled> = whole.iter().filter(after).collect();
                let got: Vec<&Filled> = resumed.iter().filter(after).collect();
                assert_eq!(got, expected, "seed {seed}, resumed from hour {cut}");
                // Hindsight: only what is within reach after it.
                let head: Vec<Point> = points
                    .iter()
                    .copied()
                    .filter(|p| p.at <= checkpoint + reach)
                    .collect();
                let early = fill(&head);
                let before = |f: &&Filled| f.at <= checkpoint;
                let expected: Vec<&Filled> = whole.iter().filter(before).collect();
                let got: Vec<&Filled> = early.iter().filter(before).collect();
                assert_eq!(got, expected, "seed {seed}, final at hour {cut}");
                compared += expected.len();
            }
        }
        assert!(
            compared > 10_000 && filled_differently > 1_000,
            "the series exercise the filter"
        );
    }

    /// The owner's gauge, 2026-12-05 to 12-11: one 11.9" storm, then six days of melt with
    /// a dip most afternoons. The arithmetic this replaced read 1.1" / 2.1" / 0.7" for
    /// 24 h / 72 h / storm on the morning of the 11th.
    fn history(with_temps: bool) -> Vec<Point> {
        let rows: Vec<(DateTime<Utc>, Option<f64>, Option<f64>)> =
            include_str!("testdata/suncrest-2026-12.csv")
                .lines()
                .filter(|l| !l.starts_with('#') && !l.is_empty())
                .map(|l| {
                    let mut f = l.split(',');
                    let at = f.next().and_then(|s| s.parse::<i64>().ok()).expect("epoch");
                    let depth = f.next().and_then(|s| s.parse::<f64>().ok());
                    let temp = f.next().and_then(|s| s.parse::<f64>().ok());
                    (DateTime::from_timestamp(at, 0).expect("valid"), depth, temp)
                })
                .collect();
        let pairs: Vec<(DateTime<Utc>, Option<f64>)> =
            rows.iter().map(|&(at, depth, _)| (at, depth)).collect();
        let temps: std::collections::BTreeMap<_, _> = rows
            .iter()
            .filter_map(|&(at, _, t)| t.map(|t| (at, t)))
            .collect();
        crate::snow::threshold::depths_from(&pairs, None)
            .into_iter()
            .map(|(at, depth_mm)| Point {
                at,
                depth_mm,
                temp_f: if with_temps {
                    temps.get(&at).copied()
                } else {
                    None
                },
            })
            .collect()
    }

    fn counted(points: &[Point]) -> Vec<(DateTime<Utc>, f64)> {
        let series: Vec<_> = fill(points)
            .into_iter()
            .map(|f| (f.at, f.depth_mm, f.not_snow))
            .collect();
        crate::snow::threshold::increments(&series)
    }

    #[test]
    fn the_real_history_counts_the_storm_and_none_of_the_dips() {
        // 2026-12-05 23:00 local (UTC-7): the storm is over.
        let storm_over = DateTime::from_timestamp(1_796_536_800, 0).expect("valid");
        for with_temps in [true, false] {
            let points = history(with_temps);
            // With everything known.
            let all = counted(&points);
            let total: f64 = all.iter().map(|&(_, mm)| mm).sum();
            assert!((290.0..=315.0).contains(&total), "storm total {total} mm");
            assert!(
                all.iter().all(|&(at, _)| at < storm_over),
                "counted after the storm"
            );
            // And as it would have looked live: at every sample after the storm, the
            // trailing 32 hours alone must count nothing in their last 24.
            for now in points
                .iter()
                .map(|p| p.at)
                .filter(|&at| at > storm_over + Duration::hours(24))
            {
                let window: Vec<Point> = points
                    .iter()
                    .copied()
                    .filter(|p| p.at > now - Duration::hours(32) && p.at <= now)
                    .collect();
                let false_snow: f64 = counted(&window)
                    .iter()
                    .filter(|&&(at, _)| at >= now - Duration::hours(24))
                    .map(|&(_, mm)| mm)
                    .sum();
                assert_eq!(false_snow, 0.0, "at {now} (temps: {with_temps})");
            }
        }
    }
}
