//! The dual-threshold accumulation walk — `get_new_snow_dual_threshold_from_table`.
//!
//! One walk over a depth series, carrying a **baseline**, the previous sample and whether a
//! rise is being counted ([`Walk`]), with three rules. It produces the list of counted
//! rises, `(instant, millimetres)`, that `snow_increments` stores and every snowfall total
//! is a sum over ([`super::totals`]).
//!
//! The walk is **one walk per gauge, not one per pass**: `snow:depth` stores its state at a
//! checkpoint and each pass resumes from there ([`resume`]). A pass that started afresh
//! would forget the level a slow storm began from and, a day later, delete what it had
//! counted.
//!
//! # Why it is not `max - min`, and not a sum of positive deltas
//!
//! Both of those were tried in the Go tree and both are recorded as defects in its own
//! migration comments:
//!
//! - **A sum of positive deltas** counts every upward wobble of a sonic sensor as snowfall.
//!   Migration 019: *"simple positive delta (captures every tiny fluctuation ...): counts
//!   every fluctuation (215 mm for 72 h — too high)"*.
//! - **`max - min`** over daily rows misses a storm that fell and settled inside one day.
//!   Same migration: *"simple delta on daily data: misses intraday accumulation (34 mm —
//!   too low)"*.
//!
//! The dual threshold is the third answer and the one that shipped: a **quick** rule for a
//! step change inside one bucket, a **gradual** rule for a slow rise away from the
//! baseline, and a **melt** rule that re-bases without counting anything. The same walk
//! produces 94 mm where the other two produce 215 and 34.
//!
//! # It runs in Rust and not in PL/pgSQL, and that is **R2**
//!
//! Go evaluates this as a `FOR ... IN EXECUTE` loop inside a PL/pgSQL function, once per
//! request on a cache miss and once per 30-second refresh otherwise. `docs/service-architecture.md`
//! §2.5's **R2** puts a value that is a function of a *window* of readings in a component
//! that maintains it, and §1.2 forbids `mw-pipeline` both `sqlx` and `mw-store` — so the
//! series arrives through `mw_component::ReadingStore::mean_series` and the walk is this
//! function. What that buys beyond layering: it is unit-testable against a constructed
//! series, which a PL/pgSQL loop reachable only through a live TimescaleDB is not.

/// A step change inside one bucket that counts as accumulation, in millimetres.
///
/// `quick_threshold FLOAT := 20.0; -- 0.8" rapid accumulation`.
pub const QUICK_MM: f64 = 20.0;

/// A rise above the carried baseline that counts as accumulation, in millimetres.
///
/// `gradual_threshold FLOAT := 15.0; -- 0.6" gradual accumulation`.
pub const GRADUAL_MM: f64 = 15.0;

/// A fall below the carried baseline that re-bases it, in millimetres.
///
/// `melt_threshold FLOAT := 10.0; -- >10mm drop = melting`.
pub const MELT_MM: f64 = 10.0;

/// How close to the base distance a reading may be before it is ignored, in millimetres.
///
/// The source query's `snowdistance < p_base_distance - 2`, which migration 011 added and
/// explained:
///
/// > *When `snowdistance` equals `base_distance` (depth = 0 mm, a valid "no snow" reading),
/// > the baseline gets reset to 0 mm. Later depth increases are then incorrectly counted as
/// > new snow.*
///
/// So a bare-ground reading **under snow** is excluded from the series rather than entered
/// as a zero. One on ground that was already bare is a zero, and [`depths_from`] has why. It
/// is a property of the *filter* and not of the walk, which is why it is applied by
/// [`depths_from`] rather than inside [`Walk::step`].
pub const BARE_GROUND_MM: f64 = 2.0;

/// How far below zero a reading may be and still be bare ground, in millimetres.
///
/// A gauge whose calibration is a few millimetres off reports bare ground as `-3`; one whose
/// calibration is wrong reports `-271`, and that is a fault, not ground.
pub const BARE_GROUND_FLOOR_MM: f64 = -10.0;

/// Whether a depth reads as bare ground: within [`BARE_GROUND_MM`] of zero or below it.
///
/// Exactly the old `snowdistance >= base - 2`, restated over the depth.
#[must_use]
pub fn is_bare(depth: f64) -> bool {
    depth <= BARE_GROUND_MM
}

/// The walk's state between two samples.
///
/// Three values, and they are the whole of it: a pass that is handed the state the last
/// one ended with continues the same walk. `Default` is the walk before any depth.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Walk {
    // `Option` and not a NaN sentinel: a NaN in the series is a datum, not the start of it.
    baseline: Option<f64>,
    previous: Option<f64>,
    counting: bool,
}

impl Walk {
    /// A walk in a known state, which is how a stored checkpoint is resumed.
    #[must_use]
    pub fn from_parts(baseline: Option<f64>, previous: Option<f64>, counting: bool) -> Self {
        Self {
            baseline,
            previous,
            counting,
        }
    }

    /// The level the next rise is measured from. `None` before any depth.
    #[must_use]
    pub fn baseline(&self) -> Option<f64> {
        self.baseline
    }

    /// The last depth the walk saw. `None` before any depth.
    #[must_use]
    pub fn previous(&self) -> Option<f64> {
        self.previous
    }

    /// Whether a rise is being counted, so that each new high counts at once.
    #[must_use]
    pub fn counting(&self) -> bool {
        self.counting
    }

    /// Take one sample, and return the millimetres it counts, if any.
    ///
    /// The three rules are the ones the module documentation describes, with two
    /// additions:
    ///
    /// * **Once a rise has been counted, each new high counts at once**, until the depth
    ///   falls [`MELT_MM`] below it. The thresholds exist to keep noise out; after they
    ///   have been cleared, withholding the next 15 mm only loses the tail of every slow
    ///   storm (the 2026-12-05 storm read 11.4" against 11.9" measured).
    /// * **A `not_snow` sample above the baseline moves the baseline up and counts
    ///   nothing** -- [`super::dips::fill`] marks a rise that happened while it was too
    ///   warm to snow. Whether or not a rule would have fired: a warm rise that stops
    ///   short of the threshold would otherwise be counted by the first unmarked sample
    ///   after it.
    ///
    /// **The first sample sets the baseline and counts nothing**, which is the Go loop's
    /// `IF prev_depth IS NULL THEN ... CONTINUE`: a gauge that has just started reporting
    /// has not had its whole depth fall.
    pub fn step(&mut self, depth: f64, not_snow: bool) -> Option<f64> {
        let (Some(prior), Some(base)) = (self.previous, self.baseline) else {
            self.baseline = Some(depth);
            self.previous = Some(depth);
            return None;
        };
        self.previous = Some(depth);
        if not_snow && depth > base {
            self.baseline = Some(depth);
            self.counting = false;
            return None;
        }
        let delta = depth - prior;
        let rise = if delta > QUICK_MM {
            // A step inside one bucket. Measured from the high already counted when there
            // is one, so a sag inside a storm is not counted twice.
            Some(if self.counting { depth - base } else { delta })
        } else if depth > base + GRADUAL_MM || (self.counting && depth > base) {
            Some(depth - base)
        } else {
            None
        };
        match rise {
            Some(mm) if mm > 0.0 && !not_snow => {
                self.baseline = Some(depth);
                self.counting = true;
                Some(mm)
            }
            _ if depth < base - MELT_MM => {
                // Settling, melt or wind: the baseline follows the snow down.
                self.baseline = Some(depth);
                self.counting = false;
                None
            }
            _ => None,
        }
    }
}

/// Walk a depth series from the beginning and return each counted rise as
/// `(instant, millimetres)`.
///
/// `series` is `(instant, depth, not_snow)`, oldest first, already filtered by
/// [`depths_from`]. No amount is ever negative: every rule either counts a positive
/// quantity or counts nothing.
pub fn increments<T: Copy>(series: &[(T, f64, bool)]) -> Vec<(T, f64)> {
    resume(Walk::default(), series).0
}

/// Continue a walk over `series`, and return what it counted and the state it ended in.
///
/// Walking a series in two halves, the second from the state the first ended in, counts
/// exactly what walking it whole does. That is the property the stored checkpoint rests on.
pub fn resume<T: Copy>(mut walk: Walk, series: &[(T, f64, bool)]) -> (Vec<(T, f64)>, Walk) {
    let mut out = Vec::new();
    for &(at, depth, not_snow) in series {
        if let Some(mm) = walk.step(depth, not_snow) {
            out.push((at, mm));
        }
    }
    (out, walk)
}

/// A **depth** series, with absent buckets and bare ground under snow dropped.
///
/// # This used to do the subtraction, and no longer does
///
/// It was `base_distance_mm - snowdistance` over a distance series — the Go read path's
/// `$2 - snowdistance`, with the station's configured base distance as `$2`. The snow gauge
/// holds its own calibration now and reports the depth derived from it
/// (`mw_codec::snowgauge`), and `mw_pipeline::enrich` stores that depth, so the series this
/// is handed is already depths and the configured base distance is read nowhere on this
/// path. The migration that backfilled `snowdepth` for the pre-cutover history is what
/// made that switch lossless.
///
/// The two filters are the ones the old query carried, restated over the depth:
///
/// * an absent bucket — one no reading fell in — is `None` here and is dropped rather than
///   interpolated;
/// * bare ground is `depth <= 2 mm` ([`is_bare`]), which is exactly the old
///   `snowdistance >= base - 2`: subtract both sides from the base and the two are the same
///   test, which `the_bare_ground_test_is_the_same_test_it_always_was` asserts. What happens
///   to a bare bucket is below.
///
/// # Bare ground before snow is a zero, not a gap
///
/// Dropping every bare bucket made the first snowy bucket of a storm the walk's baseline,
/// so it never counted: up to a bucket's worth of snowfall lost at the start of every
/// storm, and the whole depth when the gauge was offline while it fell (2026-12-05: bare
/// at 08:17, 94 mm when readings resumed at 17:44, and 3.7" missing from every total).
///
/// So a bare bucket is kept, as `0.0`, when the ground was already near bare: no depth
/// before it, or the last one at most [`MELT_MM`]. A bare bucket under a real pack is still
/// dropped, which is the dropout migration 011 guards against, and so is one below
/// [`BARE_GROUND_FLOOR_MM`], which is a calibration fault.
///
/// `prior` is the depth just before the series, when the caller knows it. Without it, a
/// dropout in a window's first bucket would read as bare ground and the walk would count
/// the whole pack: a sliding window starts on every dropout once, a window-length later.
///
/// The input is `(instant, Option<f64>)` because that is what a bucket series is, and the
/// instants come back with the depths because [`super::pelt`] needs them to label a
/// segment. The walk above does not.
pub fn depths_from<T: Copy>(series: &[(T, Option<f64>)], prior: Option<f64>) -> Vec<(T, f64)> {
    let mut kept: Vec<(T, f64)> = Vec::with_capacity(series.len());
    let mut last = prior;
    for &(at, depth) in series {
        let Some(depth) = depth.filter(|d| d.is_finite()) else {
            continue;
        };
        if !is_bare(depth) {
            kept.push((at, depth));
            last = Some(depth);
            continue;
        }
        let ground_was_bare = last.is_none_or(|last| last <= MELT_MM);
        if depth >= BARE_GROUND_FLOOR_MM && ground_was_bare {
            kept.push((at, 0.0));
            last = Some(0.0);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole of what a plain depth series counts.
    fn accumulated_mm(depths: &[f64]) -> f64 {
        let series: Vec<((), f64, bool)> = depths.iter().map(|&d| ((), d, false)).collect();
        increments(&series).into_iter().map(|(_, mm)| mm).sum()
    }

    fn depths(series: &[(i32, Option<f64>)]) -> Vec<f64> {
        depths_from(series, None)
            .into_iter()
            .map(|(_, d)| d)
            .collect()
    }

    /// A NaN in the series is a datum and not the start of it, which is what the PL/pgSQL's
    /// `prev_depth IS NULL` test distinguishes and a NaN sentinel cannot.
    #[test]
    fn a_nan_in_the_series_does_not_rebase_the_baseline() {
        // The original walks this to 35.82: the gradual rule fires at 43.22 against the
        // baseline of 27.91 for 15.31, then the quick rule for 20.51.
        let total = accumulated_mm(&[27.91, f64::NAN, 43.22, 29.09, 49.6]);
        assert!(
            (total - 35.82).abs() < 1e-9,
            "{total} should be 35.82, not 20.51"
        );
    }

    #[test]
    fn an_empty_or_single_sample_window_accumulates_nothing() {
        assert_eq!(accumulated_mm(&[]), 0.0);
        assert_eq!(
            accumulated_mm(&[120.0]),
            0.0,
            "the first sample is the baseline"
        );
    }

    /// The quick rule: a step larger than 20 mm between two consecutive samples counts
    /// whole.
    #[test]
    fn a_step_change_counts_in_full() {
        assert_eq!(accumulated_mm(&[0.0, 30.0]), 30.0);
        assert_eq!(accumulated_mm(&[0.0, 30.0, 60.0]), 60.0, "two steps");
    }

    /// The gradual rule: four 5 mm increments are below the quick threshold individually
    /// and together clear the gradual one, so they count once, from the baseline.
    #[test]
    fn a_slow_rise_counts_once_from_the_baseline() {
        let total = accumulated_mm(&[0.0, 5.0, 10.0, 15.0, 20.0]);
        assert_eq!(total, 20.0, "20 mm above the baseline, counted once");
        // And a rise that never clears the gradual threshold counts nothing, which is the
        // sensor-noise case the whole rule exists for.
        assert_eq!(accumulated_mm(&[0.0, 5.0, 10.0, 14.0]), 0.0);
    }

    /// The melt rule re-bases without counting, and the **next** storm is then measured
    /// from the settled pack rather than from the old peak.
    #[test]
    fn settling_rebases_the_baseline_and_counts_nothing() {
        // Up 30 (counted), down 20 (re-based to 10), up 30 from there (counted).
        let total = accumulated_mm(&[0.0, 30.0, 10.0, 40.0]);
        assert_eq!(total, 60.0);
        // Melt alone counts nothing.
        assert_eq!(accumulated_mm(&[100.0, 80.0, 60.0, 40.0]), 0.0);
    }

    /// A fall smaller than the melt threshold leaves the baseline where it is, which is
    /// what stops a wobbling sensor from re-basing downwards and then "accumulating" back
    /// to where it was.
    #[test]
    fn a_small_fall_does_not_rebase() {
        // 0 -> 30 counts (quick). Then 25: a 5 mm fall, below the melt threshold, so the
        // baseline stays at 30. Back to 30: a 5 mm rise, below both the quick and the
        // gradual thresholds, so nothing counts.
        assert_eq!(accumulated_mm(&[0.0, 30.0, 25.0, 30.0]), 30.0);
    }

    /// Migration 019's own numbers, as the shape of the three algorithms rather than the
    /// production figures: a series that wobbles and then accumulates is counted once by
    /// this walk and many times by a sum of positive deltas.
    #[test]
    fn the_walk_rejects_what_a_sum_of_positive_deltas_would_count() {
        // Eight 3 mm wobbles about one depth, then nothing.
        let mut series = vec![100.0];
        for i in 0..8 {
            series.push(100.0 + if i % 2 == 0 { 3.0 } else { 0.0 });
        }
        let positive_deltas: f64 = series.windows(2).map(|w| f64::max(w[1] - w[0], 0.0)).sum();
        assert!(positive_deltas >= 12.0, "a naive sum counts every wobble");
        assert_eq!(accumulated_mm(&series), 0.0, "this walk counts none of it");
    }

    /// The bare-ground filter, which migration 011 added because a depth of exactly zero
    /// under a pack re-based the baseline and made the next snowfall count twice.
    #[test]
    fn bare_ground_under_snow_is_dropped_rather_than_entered_as_zero() {
        let series = [
            (1, Some(100.0)), // kept
            (2, Some(0.0)),   // bare under 100 mm of snow: a dropout, dropped
            (3, Some(2.0)),   // the boundary, also dropped
            (4, None),        // no reading in the bucket -- dropped
            (5, Some(200.0)), // kept
            // **A depth below zero**, which the device reports when its own NVRAM
            // calibration is wrong and which is stored rather than discarded (owner
            // decision, 2026-11-21). It is further from snow than bare ground is, so this
            // filter is what keeps a mis-calibrated gauge out of the totals.
            (6, Some(-271.0)), // dropped
        ];
        assert_eq!(depths(&series), vec![100.0, 200.0]);
    }

    /// Bare ground before the snow is the zero a storm is measured from, including a
    /// gauge a few millimetres off in calibration and one that melted out.
    #[test]
    fn bare_ground_before_snow_is_a_zero() {
        let series = [
            (1, Some(-3.0)), // bare, slightly mis-calibrated
            (2, Some(1.0)),  // bare
            (3, Some(94.0)),
            (4, Some(8.0)), // melted nearly out
            (5, Some(0.0)), // and then bare
            (6, Some(40.0)),
        ];
        assert_eq!(depths(&series), vec![0.0, 0.0, 94.0, 8.0, 0.0, 40.0]);
        // A calibration fault is not bare ground, before snow or after it.
        assert_eq!(depths(&[(1, Some(-271.0)), (2, Some(50.0))]), vec![50.0]);
    }

    /// A dropout in a window's first bucket, with snow known to be on the ground before
    /// the window, is a dropout and not the zero a storm starts from.
    #[test]
    fn a_dropout_at_the_start_of_a_window_reads_against_the_depth_before_it() {
        let series = [(1, Some(1.0)), (2, Some(300.0)), (3, Some(300.0))];
        let kept: Vec<f64> = depths_from(&series, Some(300.0))
            .into_iter()
            .map(|(_, d)| d)
            .collect();
        assert_eq!(kept, vec![300.0, 300.0]);
        assert_eq!(accumulated_mm(&kept), 0.0);
        // Bare ground known before the window is the zero it starts from.
        let kept: Vec<f64> = depths_from(&series, Some(0.0))
            .into_iter()
            .map(|(_, d)| d)
            .collect();
        assert_eq!(accumulated_mm(&kept), 300.0);
    }

    /// The case that found it: bare ground, the gauge offline while 94 mm fell, then a
    /// steady climb. Every millimetre counts, not only the climb after readings resumed.
    #[test]
    fn snow_that_fell_on_bare_ground_counts_from_zero() {
        let series = [
            (1, Some(-2.0)),
            (2, Some(-3.0)),
            (3, None),
            (4, Some(94.0)),
            (5, Some(133.0)),
            (6, Some(164.0)),
            (7, Some(199.0)),
            (8, Some(219.0)),
        ];
        assert_eq!(accumulated_mm(&depths(&series)), 219.0);
    }

    #[test]
    fn a_non_finite_depth_is_dropped() {
        let series = [(1, Some(f64::NAN)), (2, Some(100.0))];
        assert_eq!(depths(&series), vec![100.0]);
    }

    /// The bare-ground test used to be `snowdistance >= base - 2` over a distance series;
    /// it is now `depth <= 2` over a depth series. Subtract both sides of the old test from
    /// the base and they are the same test, so switching the read path from the distance to
    /// the stored depth classifies every bucket as it always did.
    #[test]
    fn the_bare_ground_test_is_the_same_test_it_always_was() {
        let base = 1500.0;
        for distance in [1500.0, 1499.0, 1498.0, 1497.9, 1400.0, 1300.0, 0.5] {
            let depth = base - distance;
            let bare_before = distance >= base - BARE_GROUND_MM;
            assert_eq!(
                bare_before,
                is_bare(depth),
                "distance {distance} -> depth {depth}"
            );
        }
    }

    /// The instants travel with the depths, which is what the changepoint classifier needs
    /// and the walk does not.
    #[test]
    fn the_filter_keeps_each_depths_own_instant() {
        let series = [(7, Some(100.0)), (9, Some(200.0))];
        assert_eq!(depths_from(&series, None), vec![(7, 100.0), (9, 200.0)]);
    }

    fn plain(depths: &[f64]) -> Vec<(usize, f64, bool)> {
        depths
            .iter()
            .enumerate()
            .map(|(i, &d)| (i, d, false))
            .collect()
    }

    /// Once a rise is being counted, each new high counts at once: the last 15 mm of a
    /// slow storm is no longer lost.
    #[test]
    fn a_counted_rise_keeps_counting_each_new_high() {
        let got = increments(&plain(&[0.0, 5.0, 10.0, 16.0, 20.0, 24.0, 24.0, 27.0]));
        assert_eq!(got, vec![(3, 16.0), (4, 4.0), (5, 4.0), (7, 3.0)]);
    }

    /// And stops when the depth falls back by the melt threshold.
    #[test]
    fn counting_stops_after_a_fall() {
        let got = increments(&plain(&[0.0, 30.0, 18.0, 25.0]));
        assert_eq!(
            got,
            vec![(1, 30.0)],
            "7 mm up from a re-based 18 is under the threshold"
        );
    }

    /// A rise marked not-snow moves the baseline and counts nothing.
    #[test]
    fn a_rise_marked_not_snow_rebases_without_counting() {
        let series = [(0, 0.0, false), (1, 30.0, true), (2, 60.0, false)];
        assert_eq!(increments(&series), vec![(2, 30.0)]);
    }

    /// A warm rise that stops short of the gradual threshold still moves the baseline, so
    /// the first unmarked sample after it does not count the warm rise as snow.
    #[test]
    fn a_small_rise_marked_not_snow_is_not_counted_by_the_next_sample() {
        // 12 mm up while too warm, then 4 mm more once it has cooled: 16 mm above the old
        // level, of which none is snow yet.
        let series = [
            (0, 100.0, false),
            (1, 106.0, true),
            (2, 112.0, true),
            (3, 116.0, false),
        ];
        assert_eq!(increments(&series), vec![]);
        // And a counted storm that turns warm stops counting each new high.
        let series = [
            (0, 0.0, false),
            (1, 30.0, false),
            (2, 34.0, true),
            (3, 38.0, false),
        ];
        assert_eq!(increments(&series), vec![(1, 30.0)]);
        // A marked sample below the baseline is still settling.
        let mut walk = Walk::from_parts(Some(100.0), Some(100.0), true);
        assert_eq!(walk.step(80.0, true), None);
        assert_eq!(walk, Walk::from_parts(Some(80.0), Some(80.0), false));
    }

    /// A walk cut anywhere and resumed from the state it was cut in counts what the whole
    /// walk counts. This is what lets `snow:depth` keep a checkpoint instead of history.
    #[test]
    fn a_walk_resumed_from_its_own_state_is_the_same_walk() {
        let series: Vec<(usize, f64, bool)> = [
            0.0, 5.0, 10.0, 16.0, 20.0, 24.0, 24.0, 27.0, 14.0, 20.0, 45.0, 48.0, 30.0, 60.0,
        ]
        .iter()
        .enumerate()
        .map(|(i, &d)| (i, d, i == 11))
        .collect();
        let whole = increments(&series);
        assert!(whole.len() > 4, "{whole:?}");
        for cut in 0..=series.len() {
            let (mut counted, state) = resume(Walk::default(), &series[..cut]);
            let (rest, end) = resume(state, &series[cut..]);
            counted.extend(rest);
            assert_eq!(counted, whole, "cut at {cut}");
            assert_eq!(end, resume(Walk::default(), &series).1, "cut at {cut}");
        }
    }

    /// The slow storm that found it: 1.5 mm an hour never rises 15 mm inside any window a
    /// fresh walk starts in, and counts in full for a walk that remembers where it began.
    #[test]
    fn a_slow_rise_is_counted_only_by_a_walk_that_remembers_its_baseline() {
        let rise: Vec<(usize, f64, bool)> = (0..=288)
            .map(|i| (i, 100.0 + i as f64 * 0.125, false))
            .collect();
        let (first, state) = resume(Walk::default(), &rise[..96]);
        let (second, _) = resume(state, &rise[96..]);
        let total: f64 = first.iter().chain(&second).map(|&(_, mm)| mm).sum();
        assert_eq!(total, 36.0);
        // Started afresh eight hours in, the last eight hours alone are a 12 mm rise.
        let fresh: f64 = increments(&rise[192..]).iter().map(|&(_, mm)| mm).sum();
        assert_eq!(fresh, 0.0);
    }
}
