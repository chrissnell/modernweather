//! The plan, and the two bodies against a recording store.
//!
//! The seams are the two capability handle traits, which is what `ci/layers.toml`'s ban on
//! `sqlx` and `mw-store` in this crate buys: every one of the seven numbers is asserted
//! against a constructed bucket series, with no database anywhere. Go's equivalent
//! arithmetic is four PL/pgSQL functions reachable only through a live TimescaleDB, which
//! is why none of it has a test today.

use std::collections::BTreeMap;
use std::sync::Mutex;

use mw_component::{Access, DepthEstimate, SnowIncrement, SnowTotals, Strength, WalkCheckpoint};

use super::*;
use crate::clock::TestClock;

// ---------------------------------------------------------------------------------------
// The configuration and the store, recorded.

struct Cfg {
    database: bool,
    stations: Vec<SnowStation>,
}

impl Default for Cfg {
    fn default() -> Self {
        Self {
            database: true,
            stations: vec![gauge_row("snowgauge")],
        }
    }
}

impl SnowConfig for Cfg {
    fn has_weather_database(&self) -> bool {
        self.database
    }
    fn snow_stations(&self) -> Vec<SnowStation> {
        self.stations.clone()
    }
}

fn denver() -> Zone {
    Zone::new("America/Denver").expect("a real zone")
}

fn gauge_row(key: &str) -> SnowStation {
    SnowStation {
        key: StationKey::new(key),
        reference_temp: None,
        season_adjustment: None,
        zone: Some(denver()),
    }
}

fn gauge(key: &str) -> Gauge {
    Gauge {
        key: StationKey::new(key),
        reference_temp: None,
        season_adjustment: None,
        zone: denver(),
    }
}

/// A fixed instant with a known local date in Denver: 2026-11-12T20:00:00Z is 13:00 MST,
/// so the station's local midnight is 2026-11-12T07:00:00Z.
fn now() -> DateTime<Utc> {
    "2026-11-12T20:00:00Z"
        .parse::<DateTime<chrono::FixedOffset>>()
        .expect("an RFC 3339 instant")
        .with_timezone(&Utc)
}

/// The station's local midnight for [`now`].
fn midnight() -> DateTime<Utc> {
    units::local_midnight(now(), denver()).expect("a real midnight")
}

/// A `ReadingStore` that answers one canned series per level and records every query.
#[derive(Debug, Default)]
struct Series {
    by_level: BTreeMap<&'static str, Vec<MeanBucket>>,
    /// Another station's reading, by `(station, metric)`, answered at every level.
    readings: BTreeMap<(String, String), Vec<MeanBucket>>,
    asked: Mutex<Vec<String>>,
    broken: bool,
    /// Every read of another station's reading fails; the gauge's own depth answers.
    broken_readings: bool,
}

impl Series {
    fn with(mut self, level: BucketLevel, buckets: Vec<MeanBucket>) -> Self {
        self.by_level.insert(level.as_str(), buckets);
        self
    }

    fn with_reading(mut self, station: &str, metric: MetricKey, buckets: Vec<MeanBucket>) -> Self {
        self.readings
            .insert((station.to_string(), format!("{metric:?}")), buckets);
        self
    }

    fn broken() -> Self {
        Self {
            broken: true,
            ..Self::default()
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("not poisoned").clone()
    }
}

impl ReadingStore for Series {
    fn buckets<'a>(
        &'a self,
        _q: mw_component::BucketQuery,
    ) -> BoxFuture<'a, Result<Vec<mw_component::Bucket>, StoreError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn totals<'a>(
        &'a self,
        _q: mw_component::TotalsQuery,
    ) -> BoxFuture<'a, Result<Vec<Option<f64>>, StoreError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn series<'a>(
        &'a self,
        _q: mw_component::SeriesQuery,
    ) -> BoxFuture<'a, Result<Vec<mw_component::Bucketed>, StoreError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn mean_series<'a>(
        &'a self,
        q: MeanSeriesQuery,
    ) -> BoxFuture<'a, Result<Vec<MeanBucket>, StoreError>> {
        self.asked.lock().expect("not poisoned").push(format!(
            "{} {:?} since={} until={:?} limit={}",
            q.level, q.metric, q.since, q.until, q.limit
        ));
        if self.broken {
            return Box::pin(async {
                Err(StoreError::unavailable(std::io::Error::other(
                    "connection reset by peer",
                )))
            });
        }
        // A `let ... else` and not an `Option::map(...).unwrap_or*`, because the two checks
        // that guard this crate disagree about the latter: clippy's defaulting lint wants
        // the `Default`-valued form, and `ci/layers.toml`'s `forbidden_source` rejects that
        // spelling outright in `mw-pipeline` -- a defaulted `Option<f32>` is §1.7's
        // zero-fill with a different name. Naming the emptiness is what both are asking
        // for.
        let seeded = if q.metric == MetricKey::SnowDepth {
            self.by_level.get(q.level.as_str())
        } else if self.broken_readings {
            return Box::pin(async {
                Err(StoreError::unavailable(std::io::Error::other(
                    "connection reset by peer",
                )))
            });
        } else {
            self.readings
                .get(&(q.station.to_string(), format!("{:?}", q.metric)))
        };
        let Some(buckets) = seeded else {
            // A level this test did not seed: no buckets, which is what a station that has
            // never reported at that cadence looks like.
            return Box::pin(async { Ok(Vec::new()) });
        };
        let out: Vec<MeanBucket> = buckets
            .iter()
            .filter(|b| b.bucket >= q.since && q.until.is_none_or(|end| b.bucket < end))
            .take(q.limit)
            .copied()
            .collect();
        Box::pin(async move { Ok(out) })
    }
    fn latest<'a>(
        &'a self,
        _q: mw_component::LatestQuery,
    ) -> BoxFuture<'a, Result<Option<mw_types::Reading>, StoreError>> {
        Box::pin(async { Ok(None) })
    }
    fn span<'a>(
        &'a self,
        _q: mw_component::SpanQuery,
    ) -> BoxFuture<'a, Result<mw_component::Span, StoreError>> {
        Box::pin(async {
            Err(StoreError::rejected(std::io::Error::other(
                "no snow component reads a span",
            )))
        })
    }
    fn range<'a>(
        &'a self,
        _q: mw_component::RangeQuery,
    ) -> BoxFuture<'a, Result<mw_component::Range, StoreError>> {
        Box::pin(async { Ok(mw_component::Range::default()) })
    }
    fn almanac<'a>(
        &'a self,
        _q: mw_component::AlmanacQuery,
    ) -> BoxFuture<'a, Result<Vec<mw_component::AlmanacRecord>, StoreError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn extreme<'a>(
        &'a self,
        _q: mw_component::ExtremeQuery,
    ) -> BoxFuture<'a, Result<Option<mw_component::ExtremeBucket>, StoreError>> {
        Box::pin(async { Ok(None) })
    }
    fn raw_extreme<'a>(
        &'a self,
        _q: mw_component::RawExtremeQuery,
    ) -> BoxFuture<'a, Result<Option<mw_component::RawExtreme>, StoreError>> {
        Box::pin(async { Ok(None) })
    }
}

/// A `SnowCache` that holds estimates in memory and records what it was told to write.
#[derive(Debug, Default)]
struct Cache {
    estimates: Mutex<BTreeMap<DateTime<Utc>, f32>>,
    patches: Mutex<Vec<SnowPatch>>,
    events: Mutex<Vec<(u32, Vec<SnowEvent>)>>,
    increments: Mutex<BTreeMap<DateTime<Utc>, f32>>,
    checkpoint: Mutex<Option<WalkCheckpoint>>,
    derivations: Mutex<usize>,
}

impl Cache {
    fn patches(&self) -> Vec<SnowPatch> {
        self.patches.lock().expect("not poisoned").clone()
    }

    fn only_patch(&self) -> SnowPatch {
        let patches = self.patches();
        assert_eq!(patches.len(), 1, "expected exactly one write: {patches:?}");
        patches[0]
    }

    /// The counted snowfall the cache holds, in millimetres.
    fn counted_mm(&self) -> f64 {
        self.increments
            .lock()
            .expect("not poisoned")
            .values()
            .map(|&mm| f64::from(mm))
            .sum()
    }

    /// Counted snowfall as an earlier derivation left it, with the walk's checkpoint at
    /// `through` and no depth seen yet.
    fn counted(&self, through: DateTime<Utc>, rows: &[(DateTime<Utc>, f32)]) {
        self.increments
            .lock()
            .expect("not poisoned")
            .extend(rows.iter().copied());
        self.checkpointed(WalkCheckpoint {
            at: through,
            baseline_mm: None,
            previous_mm: None,
            counting: false,
        });
    }

    fn checkpointed(&self, checkpoint: WalkCheckpoint) {
        *self.checkpoint.lock().expect("not poisoned") = Some(checkpoint);
    }

    fn checkpoint(&self) -> Option<WalkCheckpoint> {
        *self.checkpoint.lock().expect("not poisoned")
    }

    /// The stored increments, oldest first.
    fn rows(&self) -> Vec<(DateTime<Utc>, f32)> {
        self.increments
            .lock()
            .expect("not poisoned")
            .iter()
            .map(|(&at, &mm)| (at, mm))
            .collect()
    }

    fn derivations(&self) -> usize {
        *self.derivations.lock().expect("not poisoned")
    }

    /// The stored estimates, oldest first, in inches.
    fn estimates(&self) -> Vec<(DateTime<Utc>, f32)> {
        self.estimates
            .lock()
            .expect("not poisoned")
            .iter()
            .map(|(&bucket, &depth_in)| (bucket, depth_in))
            .collect()
    }
}

impl SnowCache for Cache {
    fn totals<'a>(
        &'a self,
        _station: &'a StationKey,
    ) -> BoxFuture<'a, Result<Option<SnowTotals>, StoreError>> {
        Box::pin(async { Ok(None) })
    }

    fn store_totals<'a>(
        &'a self,
        _station: &'a StationKey,
        patch: SnowPatch,
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        self.patches.lock().expect("not poisoned").push(patch);
        Box::pin(async { Ok(()) })
    }

    fn replace_estimates<'a>(
        &'a self,
        _station: &'a StationKey,
        from: DateTime<Utc>,
        until: Option<DateTime<Utc>>,
        rows: &'a [DepthEstimate],
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        let mut estimates = self.estimates.lock().expect("not poisoned");
        estimates.retain(|&bucket, _| bucket < from || until.is_some_and(|end| bucket >= end));
        for row in rows {
            estimates.insert(row.bucket, row.depth_in);
        }
        Box::pin(async { Ok(()) })
    }

    fn estimate_series<'a>(
        &'a self,
        _station: &'a StationKey,
        _from: DateTime<Utc>,
        _until: DateTime<Utc>,
        _width: Duration,
    ) -> BoxFuture<'a, Result<Vec<DepthEstimate>, StoreError>> {
        Box::pin(async {
            Err(StoreError::rejected(std::io::Error::other(
                "no snow component reads the estimates back",
            )))
        })
    }

    fn walk_checkpoint<'a>(
        &'a self,
        _station: &'a StationKey,
    ) -> BoxFuture<'a, Result<Option<WalkCheckpoint>, StoreError>> {
        let checkpoint = self.checkpoint();
        Box::pin(async move { Ok(checkpoint) })
    }

    fn replace_increments<'a>(
        &'a self,
        _station: &'a StationKey,
        after: DateTime<Utc>,
        rows: &'a [SnowIncrement],
        checkpoint: WalkCheckpoint,
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        *self.derivations.lock().expect("not poisoned") += 1;
        let mut increments = self.increments.lock().expect("not poisoned");
        increments.retain(|&at, _| at <= after);
        for row in rows {
            increments.insert(row.at, row.amount_mm);
        }
        self.checkpointed(checkpoint);
        Box::pin(async { Ok(()) })
    }

    fn increments_since<'a>(
        &'a self,
        _station: &'a StationKey,
        from: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<Vec<SnowIncrement>, StoreError>> {
        let rows = self
            .increments
            .lock()
            .expect("not poisoned")
            .range(from..)
            .map(|(&at, &amount_mm)| SnowIncrement { at, amount_mm })
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn replace_events<'a>(
        &'a self,
        _station: &'a StationKey,
        hours: u32,
        events: &'a [SnowEvent],
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        self.events
            .lock()
            .expect("not poisoned")
            .push((hours, events.to_vec()));
        Box::pin(async { Ok(()) })
    }
}

/// The `Cx` a `Tick` body is handed.
fn cx() -> Cx {
    let (_tx, rx) = tokio::sync::watch::channel(mw_component::Generation::ZERO);
    Cx::new(
        ComponentId::new(DEPTH_ID).expect("a component id"),
        tokio_util::sync::CancellationToken::new(),
        mw_component::Generation::ZERO,
        rx,
    )
}

/// A bucket series at one cadence, from `from`, of `(distance mm)` values.
fn buckets(
    from: DateTime<Utc>,
    every: chrono::Duration,
    values: &[Option<f64>],
) -> Vec<MeanBucket> {
    values
        .iter()
        .enumerate()
        .map(|(i, &mean)| MeanBucket {
            bucket: from + every * i as i32,
            mean,
        })
        .collect()
}

/// Five-minute depth buckets through `(hours, mm)` knots, linearly interpolated. The last
/// knot's bucket is the one that closed at `ends`.
fn ramp(ends: DateTime<Utc>, knots: &[(f64, f64)]) -> Vec<MeanBucket> {
    let five = chrono::Duration::minutes(5);
    let (last, _) = knots[knots.len() - 1];
    let from = ends - five - chrono::Duration::minutes((last * 60.0).round() as i64);
    let mut values = Vec::new();
    for pair in knots.windows(2) {
        let ((h0, d0), (h1, d1)) = (pair[0], pair[1]);
        let steps = ((h1 - h0) * 12.0).round() as usize;
        for i in 0..steps {
            values.push(Some(d0 + (d1 - d0) * i as f64 / steps as f64));
        }
    }
    values.push(Some(knots[knots.len() - 1].1));
    buckets(from, five, &values)
}

/// Bare ground for two hours, a rise to 150 mm over six, flat for two.
const STORM: [(f64, f64); 4] = [(0.0, 0.0), (2.0, 0.0), (8.0, 150.0), (10.0, 150.0)];

// ---------------------------------------------------------------------------------------
// The plan.

/// Two shared components, whatever the number of gauges: each iterates every gauge inside
/// one tick, which is `window:rollup`'s shape.
#[test]
fn any_number_of_gauges_is_two_shared_components() {
    for stations in [
        vec![gauge_row("snowgauge")],
        vec![gauge_row("snowgauge"), gauge_row("summit")],
    ] {
        let cfg = Cfg {
            stations,
            ..Cfg::default()
        };
        let mut out = Vec::new();
        register(&cfg, &mut out).expect("a plannable configuration");
        let ids: Vec<&str> = out.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["snow:depth", "snow:events"]);
    }
}

#[test]
fn no_weather_database_plans_nothing() {
    let cfg = Cfg {
        database: false,
        ..Cfg::default()
    };
    let mut out = Vec::new();
    register(&cfg, &mut out).expect("not an error");
    assert!(out.is_empty(), "D-44: no database, no db:postgres");
}

#[test]
fn no_snow_gauge_plans_nothing() {
    let cfg = Cfg {
        stations: Vec::new(),
        ..Cfg::default()
    };
    let mut out = Vec::new();
    register(&cfg, &mut out).expect("not an error");
    assert!(out.is_empty(), "the ordinary case");
}

/// **Every enabled gauge is planned**, where a gauge with no configured base distance used
/// to be skipped.
///
/// The skip existed because every depth was `base - snowdistance` computed on this side. The
/// gauge reports its own depth now, so the configured number decides nothing here — and a
/// gauge calibrated after the daemon started gets its totals without a configuration
/// change, which the skip made impossible.
#[test]
fn every_gauge_is_planned_whatever_the_configuration_says_about_a_base_distance() {
    let cfg = Cfg {
        stations: vec![gauge_row("uncalibrated"), gauge_row("snowgauge")],
        ..Cfg::default()
    };
    let mut out = Vec::new();
    register(&cfg, &mut out).expect("not an error");
    let ids: Vec<&str> = out.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["snow:depth", "snow:events"]);
}

/// A gauge with no usable zone is a refusal naming the station: "today" and "this season"
/// are both station-local (**D-24**), and a silent fallback to UTC is the defect W3 §2.5's
/// consequence 2 records for the rainfall rollovers.
#[test]
fn a_gauge_with_no_time_zone_is_refused_by_name() {
    let cfg = Cfg {
        stations: vec![SnowStation {
            reference_temp: None,
            season_adjustment: None,
            key: StationKey::new("snowgauge"),
            zone: None,
        }],
        ..Cfg::default()
    };
    let mut out = Vec::new();
    let e = register(&cfg, &mut out).expect_err("a gauge with no local midnight");
    let SnowPlanError::MissingTimeZone { station } = &e else {
        panic!("expected a zone refusal, got {e:?}");
    };
    assert_eq!(station, "snowgauge");
    assert!(e.to_string().contains("timezone"), "the fix is named: {e}");
}

/// §4.3's triggers, as declared.
#[test]
fn the_triggers_are_the_tables() {
    let mut out = Vec::new();
    register(&Cfg::default(), &mut out).expect("a plannable configuration");
    let trigger = |id: &str| {
        out.iter()
            .find(|s| s.id.as_str() == id)
            .expect(id)
            .trigger
            .clone()
    };
    assert!(matches!(
        trigger("snow:depth"),
        Trigger::Every { period, deadline, first: FirstRun::AtPhase, phase: Phase::Spread, .. }
            if period == DEPTH_PERIOD && deadline == DEPTH_DEADLINE
    ));
    assert!(matches!(
        trigger("snow:events"),
        Trigger::Every { period, deadline, .. }
            if period == SLOW_PERIOD && deadline == SLOW_DEADLINE
    ));
}

/// `SnowCache` **H W** and `ReadingStore` **H** — §4.3's table.
#[test]
fn the_needs_are_the_tables() {
    let mut out = Vec::new();
    register(&Cfg::default(), &mut out).expect("a plannable configuration");
    for spec in &out {
        assert!(spec.provides.is_empty(), "{} provides nothing", spec.id);
        let cache = spec
            .requires
            .iter()
            .find(|n| n.capability == Capability::SnowCache)
            .unwrap_or_else(|| panic!("{} requires SnowCache", spec.id));
        assert_eq!(cache.strength, Strength::Hard, "{}", spec.id);
        assert_eq!(cache.access, Access::Write, "{}", spec.id);
        assert!(
            spec.requires
                .iter()
                .any(|n| n.capability == Capability::ReadingStore),
            "{} reads buckets",
            spec.id
        );
        assert_eq!(spec.requires.len(), 2);
    }
}

/// A digest that did not move is a component the plan diff does not restart. The gauges and
/// their zones here; the season adjustment in
/// `changing_the_adjustment_changes_the_digest`; **and no calibration, because there is not
/// one on this side any more** — `digest_of` says why.
#[test]
fn the_digest_follows_the_gauges_and_their_zones() {
    let digest_of = |cfg: &Cfg| {
        let mut out = Vec::new();
        register(cfg, &mut out).expect("a plannable configuration");
        out.iter()
            .find(|s| s.id.as_str() == DEPTH_ID)
            .expect("the depth refresh")
            .config_digest
    };
    let base = digest_of(&Cfg::default());
    assert_eq!(base, digest_of(&Cfg::default()), "pure");
    assert_ne!(
        base,
        digest_of(&Cfg {
            stations: vec![SnowStation {
                zone: Some(Zone::new("America/Phoenix").expect("a real zone")),
                ..gauge_row("snowgauge")
            }],
            ..Cfg::default()
        }),
        "a gauge in another zone has another midnight"
    );
    assert_ne!(
        base,
        digest_of(&Cfg {
            stations: vec![gauge_row("snowgauge"), gauge_row("summit"),],
            ..Cfg::default()
        }),
        "a second gauge"
    );
}

// ---------------------------------------------------------------------------------------
// snow:depth.

fn depth_body(series: Series, cache: Arc<Cache>) -> Depth {
    Depth {
        gauges: Arc::from(vec![gauge("snowgauge")]),
        cache: cache as Arc<dyn SnowCache>,
        store: Arc::new(series) as Arc<dyn ReadingStore>,
        clock: Arc::new(TestClock::new(now())),
        attempted: Mutex::default(),
        failing: Mutex::default(),
    }
}

/// The snowfall rate's two-sample rule: the newest within five minutes and the one nearest
/// thirty minutes ago, extrapolated from half an hour to an hour.
#[test]
fn the_snowfall_rate_is_the_half_hour_delta_doubled() {
    // Two samples of stored **depth**: 200 mm half an hour ago, 225 mm a minute ago.
    // Twenty-five millimetres in half an hour is 50 mm an hour, which is 2.0 inches.
    //
    // These used to be distances -- 1300 falling to 1275 -- and the series this reads
    // became depths when `/snow` moved onto the stored column. Seeded the old way this
    // test asserted that a pack getting SHALLOWER was snowing at two inches an hour.
    let series = vec![
        MeanBucket {
            bucket: now() - chrono::Duration::minutes(30),
            mean: Some(200.0),
        },
        MeanBucket {
            bucket: now() - chrono::Duration::minutes(1),
            mean: Some(225.0),
        },
    ];
    assert_eq!(rate(&series, now()), Some(2.0));
}

/// Both samples are required. `None` leaves the stored rate alone, where Go writes zero —
/// a gauge that has stopped reporting has an unknown rate, not a zero one.
#[test]
fn the_rate_needs_both_samples_and_is_absent_rather_than_zero_without_them() {
    let fresh = MeanBucket {
        bucket: now() - chrono::Duration::minutes(1),
        mean: Some(225.0),
    };
    let lagged = MeanBucket {
        bucket: now() - chrono::Duration::minutes(30),
        mean: Some(200.0),
    };
    assert_eq!(rate(&[fresh], now()), None, "no older sample");
    assert_eq!(rate(&[lagged], now()), None, "no fresh sample");
    assert_eq!(rate(&[], now()), None, "nothing at all");
    // A fresh sample that is not fresh enough is not a sample.
    let stale = MeanBucket {
        bucket: now() - chrono::Duration::minutes(6),
        mean: Some(225.0),
    };
    assert_eq!(
        rate(&[lagged, stale], now()),
        None,
        "six minutes is too old"
    );
    // And an older sample outside the two-minute tolerance is not one either.
    let drifted = MeanBucket {
        bucket: now() - chrono::Duration::minutes(34),
        mean: Some(200.0),
    };
    assert_eq!(rate(&[drifted, fresh], now()), None);
}

/// Settling is not negative snowfall: Go's `if snowfall_30min <= 0 then return 0`.
#[test]
fn a_shrinking_pack_has_a_rate_of_zero_and_not_a_negative_one() {
    // A depth of 225 mm settling to 200: the pack lost 25 mm, which is not snowfall.
    let series = vec![
        MeanBucket {
            bucket: now() - chrono::Duration::minutes(30),
            mean: Some(225.0),
        },
        MeanBucket {
            bucket: now() - chrono::Duration::minutes(1),
            mean: Some(200.0),
        },
    ];
    assert_eq!(rate(&series, now()), Some(0.0));
}

// ---------------------------------------------------------------------------------------
// The tables.

/// The four chart ranges are the four the `snow_events.hours` `CHECK` permits, and every
/// one of them stays inside the detector's point cap.
#[test]
fn every_event_window_fits_the_detectors_bound() {
    let hours: Vec<u32> = EVENT_WINDOWS.iter().map(|w| w.hours).collect();
    assert_eq!(hours, vec![24, 72, 168, 744]);
    for window in EVENT_WINDOWS {
        // Go's own `days = hours / 24 + 1`.
        assert_eq!(window.days as u32, window.hours / 24 + 1, "{window:?}");
        let points = (window.days as u64 * 86_400) / window.level.span().as_secs();
        assert!(
            points <= pelt::MAX_POINTS as u64,
            "{window:?} is {points} buckets, over the {} cap",
            pelt::MAX_POINTS
        );
        assert_eq!(window.kernel % 2, 1, "an odd median kernel: {window:?}");
        // About five hours of smoothing at either level, which is Go's
        // `getSmoothingWindow`: 61 five-minute buckets is 305 minutes and 5 hourly ones is
        // 300, and the comment it carries says "~5 hours" for exactly that reason.
        let smoothed = window.kernel as u64 * window.level.span().as_secs();
        assert!(
            (18_000..=18_300).contains(&smoothed),
            "{window:?} smooths over {smoothed} seconds"
        );
    }
}

/// One read of a band stays under the store's own row cap, and the bands together cover a
/// whole season at levels the schema still has.
///
/// **This is the Critical the review found, as an assertion.** The 5-minute level is
/// retained for 14 days (`migrations/20261029234500_...sql`), so a one-level backfill from
/// 1 October reads nothing before the horizon and `snowseason` silently reports only the
/// newest fortnight. Each phase's window must therefore be inside its level's policy, and
/// the phases must reach back far enough for the longest season.
#[test]
fn the_backfill_reads_each_level_only_as_far_back_as_it_is_retained() {
    // The retention policies, from the migration. Day is unbounded.
    let retained = |level: BucketLevel| -> Option<u64> {
        match level {
            BucketLevel::Minute => Some(7 * 86_400),
            BucketLevel::FiveMinute => Some(14 * 86_400),
            BucketLevel::Hour => Some(90 * 86_400),
            BucketLevel::Day => None,
        }
    };
    let mut previous: Option<Duration> = None;
    for (level, horizon) in BACKFILL {
        if let Some(policy) = retained(level) {
            assert!(
                horizon.as_secs() < policy,
                "{level} is read over {} days and retained for {} -- the older part of \
                 that window does not exist",
                horizon.as_secs() / 86_400,
                policy / 86_400
            );
            // One read per band, so a band has to fit in one.
            let buckets = horizon.as_secs() / level.span().as_secs();
            assert!(
                buckets <= PASS_BUCKETS as u64,
                "{level}'s band is {buckets} buckets, over the {PASS_BUCKETS} one read asks for"
            );
        } else {
            assert_eq!(horizon, Duration::MAX, "{level} is the unbounded one");
        }
        // Coarser levels reach further back, so the phases partition history with no gap.
        if let Some(previous) = previous {
            assert!(
                horizon > previous,
                "{level} must reach past the level before it"
            );
        }
        previous = Some(horizon);
    }
    // The coarsest level is unbounded, so a season of any length is covered; the finest is
    // the one the steady state uses.
    assert_eq!(BACKFILL[0].0, BucketLevel::FiveMinute);
    assert_eq!(BACKFILL[BACKFILL.len() - 1].1, Duration::MAX);
    const _: () = assert!(
        PASS_BUCKETS <= 10_000,
        "a read must stay under mw_store::reader::MAX_ROWS, or a backfill is silently \
         truncated to its oldest buckets"
    );
}

/// Every class the classifier can produce is in the roster the migration's `CHECK` mirrors.
#[test]
fn the_event_classes_are_the_migrations_four() {
    let names: Vec<&str> = EVENT_CLASSES.iter().map(|c| c.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "accumulation",
            "plateau",
            "redistribution",
            "spike_then_settle"
        ]
    );
    let contributing: Vec<&str> = EVENT_CLASSES
        .iter()
        .filter(|c| c.contributes())
        .map(|c| c.as_str())
        .collect();
    assert_eq!(
        contributing,
        vec!["accumulation", "spike_then_settle"],
        "which is what the table ties a non-null accumulation_mm to"
    );
}

/// The parts that need a real `tokio` runtime, and therefore cannot run under `--cfg loom`.
///
/// That flag applies to every crate in the graph, and `tokio` gates its whole `net` module
/// behind `#![cfg(not(loom))]` -- so `runtime::Builder::build` asserts the I/O driver is
/// disabled and a `#[tokio::test]` panics before its body runs. `super::super::rollup::tests`'
/// `driven` module, `super::super::snapshot::tests`' and `super::super::writer`'s `adapter`
/// carry the same guard for the same reason, and `.github/workflows/pr.yml`'s loom job
/// explains the flag's reach in full.
///
/// **Nothing excluded here is a concurrency model.** These two components hold no
/// lock-free state of their own: each tick reads a bucket series and writes a cache row
/// through a capability handle, and every shared datum is behind the store's own pool. What
/// they are is `async` because the handles are, which is a property of the seam and not of
/// the arithmetic -- and the arithmetic, which is the part worth modelling, is in
/// `super::dips`, `super::threshold`, `super::totals`, `super::pelt` and `super::units`,
/// all of which are synchronous and all of which run under loom.
#[cfg(not(loom))]
mod driven {
    use super::*;

    /// `snow:depth` writes every column of the totals row.
    #[tokio::test]
    async fn the_depth_refresh_writes_every_column() {
        // Stored **depth** buckets, where this used to seed distances against a 1500 mm
        // configured base: currently 254 mm of snow, which is ten inches.
        let minutes = buckets(
            now() - chrono::Duration::minutes(59),
            chrono::Duration::minutes(1),
            &(0..60)
                .map(|i| Some(if i < 30 { 200.0 } else { 254.0 }))
                .collect::<Vec<_>>(),
        );
        // Since midnight, at the five-minute level: a 60 mm step, which the quick rule counts.
        let five = buckets(
            midnight(),
            chrono::Duration::minutes(5),
            &[Some(194.0), Some(194.0), Some(254.0), Some(254.0)],
        );
        let cache = Arc::new(Cache::default());
        let series = Series::default()
            .with(BucketLevel::Minute, minutes)
            .with(BucketLevel::FiveMinute, five);
        let mut body = depth_body(series, Arc::clone(&cache));
        body.tick(&cx()).await.expect("a successful occurrence");

        let patch = cache.only_patch();
        assert_eq!(patch.depth, Some(10.0), "254 mm is ten inches");
        assert!(patch.fall_rate.is_some(), "both rate samples were present");
        assert!(patch.source_through.is_some());
        // 60 mm since midnight, thirteen hours ago: the same snow in every total.
        assert_eq!(patch.today, Some(2.4));
        assert_eq!(patch.storm, Some(2.4));
        assert_eq!(patch.last24, Some(2.4));
        assert_eq!(patch.last72, Some(2.4));
        assert_eq!(patch.season, Some(2.4));
    }

    /// A gauge drifting upward on a clear night has a rate of zero: the walk counted
    /// nothing, so the half-hour delta is noise. Suncrest, 2026-12-21: 126 to 135 mm in
    /// twenty-five minutes with no snow, served as 0.2"/hr.
    #[tokio::test]
    async fn a_drifting_gauge_with_nothing_counted_has_a_rate_of_zero() {
        let minutes = buckets(
            now() - chrono::Duration::minutes(59),
            chrono::Duration::minutes(1),
            &(0..60)
                .map(|i| Some(126.0 + f64::from(i) * 0.2))
                .collect::<Vec<_>>(),
        );
        assert!(
            rate(&minutes, now()).is_some_and(|r| r > 0.0),
            "the delta alone reads as snowfall"
        );
        let cache = Arc::new(Cache::default());
        cache.counted(now(), &[(now() - chrono::Duration::hours(2), 30.0)]);
        let series = Series::default().with(BucketLevel::Minute, minutes);
        depth_body(series, Arc::clone(&cache))
            .tick(&cx())
            .await
            .expect("a successful occurrence");

        let patch = cache.only_patch();
        assert_eq!(
            patch.fall_rate,
            Some(0.0),
            "nothing counted in the last hour"
        );
        assert_eq!(patch.last24, Some(1.2), "and the totals are untouched");
    }

    /// Snowfall the walk counted within the hour lets the half-hour delta through.
    #[tokio::test]
    async fn a_rate_with_snowfall_counted_in_the_last_hour_is_the_delta() {
        let minutes = buckets(
            now() - chrono::Duration::minutes(59),
            chrono::Duration::minutes(1),
            &(0..60)
                .map(|i| Some(if i < 30 { 200.0 } else { 254.0 }))
                .collect::<Vec<_>>(),
        );
        let expected = rate(&minutes, now());
        assert!(expected.is_some_and(|r| r > 0.0));
        let cache = Arc::new(Cache::default());
        cache.counted(now(), &[(now() - chrono::Duration::minutes(20), 54.0)]);
        let series = Series::default().with(BucketLevel::Minute, minutes);
        depth_body(series, Arc::clone(&cache))
            .tick(&cx())
            .await
            .expect("a successful occurrence");

        assert_eq!(cache.only_patch().fall_rate, expected);
    }

    /// The gate's window is the last hour: an increment 59 minutes ago opens it and one 61
    /// minutes ago does not. A gauge never derived has no increments to say either way.
    #[tokio::test]
    async fn the_rate_gate_is_snowfall_counted_in_the_last_hour() {
        let falling = |ago: i64| async move {
            let cache = Arc::new(Cache::default());
            cache.counted(now(), &[(now() - chrono::Duration::minutes(ago), 20.0)]);
            depth_body(Series::default(), cache)
                .snowfall(&gauge("snowgauge"), now())
                .await
                .expect("a successful read")
                .1
        };
        assert_eq!(falling(59).await, Some(true));
        assert_eq!(falling(61).await, Some(false));
        let never = depth_body(Series::default(), Arc::new(Cache::default()))
            .snowfall(&gauge("snowgauge"), now())
            .await
            .expect("a successful read")
            .1;
        assert_eq!(never, None);
    }

    fn depth_for(gauge: Gauge, series: Series, cache: &Arc<Cache>, clock: &TestClock) -> Depth {
        Depth {
            gauges: Arc::from(vec![gauge]),
            cache: Arc::clone(cache) as Arc<dyn SnowCache>,
            store: Arc::new(series) as Arc<dyn ReadingStore>,
            clock: Arc::new(clock.clone()),
            attempted: Mutex::default(),
            failing: Mutex::default(),
        }
    }

    fn inches(mm: f64) -> Option<f32> {
        Some(units::serving_inches(mm))
    }

    /// One storm is the same number in all five totals, because all five are sums over the
    /// one list of counted snowfall.
    #[tokio::test]
    async fn a_storm_is_counted_in_all_five_totals() {
        let cache = Arc::new(Cache::default());
        let series = Series::default().with(BucketLevel::FiveMinute, ramp(now(), &STORM));
        let mut body = depth_body(series, Arc::clone(&cache));
        body.tick(&cx()).await.expect("a successful occurrence");

        let patch = cache.only_patch();
        assert_eq!(inches(150.0), Some(5.9));
        assert_eq!(patch.today, Some(5.9), "it fell after local midnight");
        assert_eq!(patch.last24, Some(5.9));
        assert_eq!(patch.last72, Some(5.9));
        assert_eq!(patch.storm, Some(5.9));
        assert_eq!(patch.season, Some(5.9));
        assert!(
            (cache.counted_mm() - 150.0).abs() < 0.01,
            "the whole rise from bare ground: {}",
            cache.counted_mm()
        );
    }

    /// The gauge's afternoon dip: down 20 mm in an hour, back in two. Nothing fell.
    #[tokio::test]
    async fn a_dip_that_recovers_adds_nothing_to_any_total() {
        let cache = Arc::new(Cache::default());
        let dip = [
            (0.0, 190.0),
            (12.0, 190.0),
            (13.0, 170.0),
            (15.0, 190.0),
            (21.0, 190.0),
        ];
        let series = Series::default().with(BucketLevel::FiveMinute, ramp(now(), &dip));
        let mut body = depth_body(series, Arc::clone(&cache));
        body.tick(&cx()).await.expect("a successful occurrence");

        let patch = cache.only_patch();
        assert_eq!(patch.today, Some(0.0));
        assert_eq!(patch.last24, Some(0.0));
        assert_eq!(patch.last72, Some(0.0));
        assert_eq!(patch.storm, Some(0.0));
        assert_eq!(patch.season, Some(0.0));
        assert_eq!(cache.derivations(), 1, "derived, and nothing was counted");
        assert!(cache.counted_mm().abs() < 1e-9);
    }

    /// The estimates are the depth with the dips erased: through the dip they hold the
    /// level the pack was at before it.
    #[tokio::test]
    async fn the_estimates_hold_the_old_level_through_a_dip() {
        let cache = Arc::new(Cache::default());
        let dip = [
            (0.0, 190.0),
            (12.0, 190.0),
            (13.0, 170.0),
            (15.0, 190.0),
            (21.0, 190.0),
        ];
        let raw = ramp(now(), &dip);
        let series = Series::default().with(BucketLevel::FiveMinute, raw.clone());
        let mut body = depth_body(series, Arc::clone(&cache));
        body.tick(&cx()).await.expect("a successful occurrence");

        let estimates = cache.estimates();
        assert_eq!(estimates.len(), raw.len(), "one per reading");
        for (bucket, depth_in) in estimates {
            assert!(
                (depth_in - 7.48).abs() < 0.005,
                "190 mm is 7.48 in, at {bucket}: {depth_in}"
            );
        }
    }

    /// With no dip to erase, the estimates are the depth the gauge reported.
    #[tokio::test]
    async fn the_estimates_of_a_steady_rise_are_the_raw_depth() {
        let cache = Arc::new(Cache::default());
        let raw = ramp(now(), &STORM);
        let series = Series::default().with(BucketLevel::FiveMinute, raw.clone());
        let mut body = depth_body(series, Arc::clone(&cache));
        body.tick(&cx()).await.expect("a successful occurrence");

        let estimates = cache.estimates();
        assert_eq!(estimates.len(), raw.len());
        for ((bucket, depth_in), reading) in estimates.into_iter().zip(&raw) {
            assert_eq!(bucket, reading.bucket);
            let mm = reading.mean.expect("every bucket has a reading");
            assert!(
                (f64::from(depth_in) - mm / units::MM_PER_INCH).abs() < 1e-4,
                "{mm} mm at {bucket}: {depth_in} in"
            );
        }
    }

    /// A later pass replaces the estimates after its checkpoint and leaves the older ones.
    #[tokio::test]
    async fn a_re_derivation_replaces_only_the_recent_estimates() {
        let cache = Arc::new(Cache::default());
        // Flat at 190 mm for three days.
        let raw = ramp(now(), &[(0.0, 190.0), (72.0, 190.0)]);
        let series = Series::default().with(BucketLevel::FiveMinute, raw.clone());
        let clock = TestClock::new(now() - chrono::Duration::hours(36));
        let mut body = depth_for(gauge("snowgauge"), series, &cache, &clock);
        body.tick(&cx()).await.expect("a successful occurrence");
        let first = cache.estimates();
        assert!(!first.is_empty());

        clock.advance(chrono::Duration::hours(36));
        body.tick(&cx()).await.expect("a successful occurrence");
        let second = cache.estimates();
        assert_eq!(second.len(), raw.len(), "one per reading, none twice");
        assert_eq!(&second[..first.len()], &first[..], "the older ones stand");
    }

    /// Two storms with a melt between them: the season is both, where `max - first` counted
    /// the second only by what it added over the first's peak.
    #[tokio::test]
    async fn two_storms_separated_by_a_melt_add_up_for_the_season() {
        let cache = Arc::new(Cache::default());
        // The first storm, a 48-hour decline to 60 mm, then 80 mm more over six hours.
        let mut knots = STORM.to_vec();
        knots.extend([(58.0, 60.0), (64.0, 140.0)]);
        let series = Series::default().with(BucketLevel::FiveMinute, ramp(now(), &knots));
        // The first tick is at the end of the first storm's flat.
        let clock = TestClock::new(now() - chrono::Duration::hours(54));
        let mut body = depth_for(gauge("snowgauge"), series, &cache, &clock);
        body.tick(&cx()).await.expect("a successful occurrence");
        let first = cache.only_patch();
        assert_eq!(first.season, Some(5.9));
        assert_eq!(first.storm, Some(5.9));
        assert_eq!(first.last24, Some(5.9));

        clock.advance(chrono::Duration::hours(54));
        body.tick(&cx()).await.expect("a successful occurrence");
        let second = cache.patches()[1];
        // The second storm counts from the level the melt rule left the baseline at, which
        // trails the pack down in `MELT_MM` steps: within that of the 80 mm that fell.
        let fell = cache.counted_mm() - 150.0;
        assert!(
            (80.0 - threshold::MELT_MM..=80.0).contains(&fell),
            "the second storm, from the new lower level: {fell} mm"
        );
        assert_eq!(second.storm, inches(fell), "the second storm alone");
        assert_eq!(second.last24, second.storm);
        assert_eq!(second.today, second.storm);
        assert_eq!(
            second.last72,
            inches(150.0 + fell),
            "both are inside three days"
        );
        assert_eq!(
            second.season,
            inches(150.0 + fell),
            "and both are this season's"
        );
    }

    /// The operator's missed-storm correction is added to what was counted, once.
    #[tokio::test]
    async fn the_season_adjustment_is_added_once() {
        let cache = Arc::new(Cache::default());
        let series = Series::default().with(BucketLevel::FiveMinute, ramp(now(), &STORM));
        let corrected = Gauge {
            season_adjustment: Some(SeasonAdjustment {
                amount_mm: 100.0,
                set_at: now() - chrono::Duration::days(1),
            }),
            ..gauge("snowgauge")
        };
        let clock = TestClock::new(now());
        let mut body = depth_for(corrected, series, &cache, &clock);
        body.tick(&cx()).await.expect("a successful occurrence");
        // A second tick does not add it again.
        clock.advance(chrono::Duration::minutes(10));
        body.tick(&cx()).await.expect("a successful occurrence");

        for patch in cache.patches() {
            assert_eq!(patch.season, inches(250.0));
            assert_eq!(patch.season, Some(9.8));
            assert_eq!(
                patch.last72,
                Some(5.9),
                "the correction is the season's alone"
            );
            assert_eq!(patch.storm, Some(5.9));
        }
    }

    /// The reference thermometer decides the one case the depth cannot: a drop that comes
    /// back and goes on well above where it was.
    #[tokio::test]
    async fn the_reference_thermometer_is_read() {
        let depth = ramp(
            now(),
            &[
                (0.0, 188.0),
                (12.0, 188.0),
                (13.0, 168.0),
                (14.0, 170.5),
                (18.0, 239.0),
                (30.0, 239.0),
            ],
        );
        let referenced = || Gauge {
            reference_temp: Some(ReferenceTemp {
                station: StationKey::new("wx"),
                metric: MetricKey::OutTemp,
            }),
            ..gauge("snowgauge")
        };
        let last24_at = |temp_f: Option<f64>| {
            let depth = depth.clone();
            async move {
                let cache = Arc::new(Cache::default());
                let mut series = Series::default().with(BucketLevel::FiveMinute, depth.clone());
                if let Some(temp_f) = temp_f {
                    let temps = depth
                        .iter()
                        .map(|b| MeanBucket {
                            bucket: b.bucket,
                            mean: Some(temp_f),
                        })
                        .collect();
                    series = series.with_reading("wx", MetricKey::OutTemp, temps);
                }
                let mut body = depth_for(referenced(), series, &cache, &TestClock::new(now()));
                body.tick(&cx()).await.expect("a successful occurrence");
                (cache.only_patch().last24, cache.counted_mm())
            }
        };
        assert_eq!(
            last24_at(Some(40.0)).await.0,
            Some(0.0),
            "too warm to snow, so the rise is not snowfall"
        );
        assert_eq!(
            last24_at(Some(25.0)).await.0,
            inches(239.0 - 188.0),
            "too cold to melt, so the drop was the sensor and the snow counts from the old level"
        );
        assert_eq!(inches(239.0 - 188.0), Some(2.0));
        // No temperature for that station: assume melt, and count from the bottom -- or,
        // as the walk has it, from within `MELT_MM` of the bottom.
        let (last24, counted) = last24_at(None).await;
        let from_the_bottom = 239.0 - 168.0;
        assert!(
            (from_the_bottom - threshold::MELT_MM..=from_the_bottom).contains(&counted),
            "{counted} mm"
        );
        assert_eq!(last24, inches(counted));
    }

    /// The increments are derived once per 5-minute bucket, not once per 30-second tick.
    #[tokio::test]
    async fn a_second_tick_inside_five_minutes_does_not_re_derive() {
        let cache = Arc::new(Cache::default());
        let series = Series::default().with(BucketLevel::FiveMinute, ramp(now(), &STORM));
        let clock = TestClock::new(now());
        let mut body = depth_for(gauge("snowgauge"), series, &cache, &clock);
        body.tick(&cx()).await.expect("a successful occurrence");
        clock.advance(chrono::Duration::seconds(30));
        body.tick(&cx()).await.expect("a successful occurrence");
        assert_eq!(cache.derivations(), 1);
        assert_eq!(cache.patches().len(), 2, "the totals are still written");
        assert_eq!(cache.patches()[1].last24, Some(5.9));

        clock.advance(chrono::Duration::minutes(5));
        body.tick(&cx()).await.expect("a successful occurrence");
        assert_eq!(cache.derivations(), 2, "the next bucket");
    }

    /// **`/snow` has no recency filter and must not acquire one.** A tick that finds no reading
    /// writes no row at all, so the stored depth persists — which is what reproduces "an offline
    /// gauge returns its last known depth indefinitely" (W1 Decision 16).
    #[tokio::test]
    async fn a_gauge_with_no_recent_reading_leaves_its_row_alone() {
        let cache = Arc::new(Cache::default());
        let mut body = depth_body(Series::default(), Arc::clone(&cache));
        body.tick(&cx()).await.expect("a successful occurrence");
        assert!(
            cache.patches().is_empty(),
            "an empty window writes nothing -- not a row of zeros"
        );
    }

    /// A gauge that has never reported gets **no row**, which is what keeps "no row at all"
    /// (fixture `snow-device-never-reported`) distinguishable from "a row of zeros".
    #[tokio::test]
    async fn nothing_computable_means_no_row_rather_than_a_row_of_zeros() {
        let cache = Arc::new(Cache::default());
        // A bucket exists but carries no reading, which is a gauge that is configured and
        // silent.
        let minutes = buckets(
            now() - chrono::Duration::minutes(10),
            chrono::Duration::minutes(1),
            &[None, None, None],
        );
        let mut body = depth_body(
            Series::default().with(BucketLevel::Minute, minutes),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        assert!(cache.patches().is_empty());
    }

    /// A store failure is a failed occurrence, so the supervisor records it and the next tick
    /// is the retry — rather than a tick that quietly wrote nothing.
    #[tokio::test]
    async fn a_store_failure_fails_the_occurrence() {
        let cache = Arc::new(Cache::default());
        let mut body = depth_body(Series::broken(), Arc::clone(&cache));
        let e = body.tick(&cx()).await.expect_err("the read failed");
        assert!(matches!(e, ComponentError::Tick { .. }), "{e:?}");
        assert!(cache.patches().is_empty());
    }

    /// Snow that fell on bare ground while the gauge was offline is counted
    /// (2026-12-05: bare at 08:17, 94 mm when readings resumed at 17:44).
    #[tokio::test]
    async fn snow_that_fell_on_bare_ground_while_the_gauge_was_offline_is_counted() {
        let mut values = vec![Some(-2.0), Some(-3.0)];
        // Nine hours with no reading: longer than the dip filter's memory.
        values.extend([None; 108]);
        values.extend([Some(94.0), Some(94.0)]);
        let five = buckets(
            now() - chrono::Duration::hours(12),
            chrono::Duration::minutes(5),
            &values,
        );
        let cache = Arc::new(Cache::default());
        let mut body = depth_body(
            Series::default().with(BucketLevel::FiveMinute, five),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        let patch = cache.only_patch();
        assert_eq!(patch.storm, Some(3.7));
        assert_eq!(patch.last24, Some(3.7));
        assert_eq!(patch.season, Some(3.7));
    }

    /// The same history, derived a second time once the bare ground has left the read:
    /// the gauge's first reading is then the first the pass sees, and it still counts,
    /// because the walk resumes with the bare ground as its baseline.
    #[tokio::test]
    async fn a_later_pass_keeps_what_was_counted_at_the_first_reading_after_a_gap() {
        // Bare ground, then nothing for two days, then 94 mm.
        let mut values = vec![Some(0.0), Some(0.0)];
        values.extend([None; 576]);
        values.extend([Some(94.0); 12]);
        let five = buckets(
            now() - chrono::Duration::hours(49) - chrono::Duration::minutes(10),
            chrono::Duration::minutes(5),
            &values,
        );
        let cache = Arc::new(Cache::default());
        let clock = TestClock::new(now());
        let mut body = depth_for(
            gauge("snowgauge"),
            Series::default().with(BucketLevel::FiveMinute, five),
            &cache,
            &clock,
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        assert_eq!(cache.only_patch().season, Some(3.7));

        // Thirty-three hours on, the checkpoint and the read before it are inside the gap.
        assert_eq!(
            cache.checkpoint().and_then(|c| c.previous_mm),
            Some(0.0),
            "the walk was left on bare ground"
        );
        clock.advance(chrono::Duration::hours(33));
        body.tick(&cx()).await.expect("a successful occurrence");
        assert_eq!(cache.derivations(), 2);
        let patch = cache.patches()[1];
        assert_eq!(patch.season, Some(3.7), "still counted");
        assert_eq!(patch.last72, Some(3.7));
        assert_eq!(patch.last24, Some(0.0), "and it has left the last day");
    }

    /// A reading of bare ground under a real pack is a dropout: it is dropped, so the
    /// reading after it is not a rise.
    #[tokio::test]
    async fn a_dropout_under_snow_counts_nothing() {
        let five = buckets(
            now() - chrono::Duration::hours(25),
            chrono::Duration::minutes(5),
            &[Some(300.0), Some(1.0), Some(300.0), Some(300.0)],
        );
        let cache = Arc::new(Cache::default());
        let mut body = depth_body(
            Series::default().with(BucketLevel::FiveMinute, five),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        let patch = cache.only_patch();
        assert_eq!(patch.storm, Some(0.0));
        assert_eq!(patch.last72, Some(0.0));
    }

    /// The totals are the stored depth series, walked by the quick rule.
    ///
    /// **What this test used to be about.** `calculate_storm_snowfall` carries
    /// `base_dist := 1798.0; -- TODO: Pass this as parameter from application`, so under Go
    /// every station's storm total was computed against the owner's own gauge height; this
    /// asserted that the *station's* base distance was used instead. There is no base
    /// distance in this path any more -- the gauge subtracts its own, in NVRAM -- so what is
    /// left to assert is the walk itself over the depths the column holds.
    #[tokio::test]
    async fn the_storm_total_is_computed_from_the_stored_depth() {
        // Flat at 200 mm, then a step to 300 -- a hundred millimetres, which the quick
        // rule counts whole.
        let five = buckets(
            now() - chrono::Duration::hours(23),
            chrono::Duration::minutes(5),
            &[
                Some(200.0),
                // 1 mm under 200 mm of snow is a dropout, so it is dropped rather than
                // re-basing the walk at zero.
                Some(1.0),
                Some(300.0),
            ],
        );
        let cache = Arc::new(Cache::default());
        let minutes = buckets(
            now() - chrono::Duration::minutes(1),
            chrono::Duration::minutes(1),
            &[Some(300.0)],
        );
        let mut body = depth_body(
            Series::default()
                .with(BucketLevel::FiveMinute, five)
                .with(BucketLevel::Minute, minutes),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        let patch = cache.only_patch();
        // 200 -> 300 is a 100 mm step: 3.9 inches. The dropped 1 mm contributes nothing.
        assert_eq!(patch.storm, Some(3.9));
    }

    /// A gauge never derived reads the minute level, then the whole season banded by
    /// level, oldest first, each read bounded.
    #[tokio::test]
    async fn the_depth_refresh_reads_the_minute_level_and_then_the_season_by_level() {
        let series = Series::default();
        let store = Arc::new(series);
        let mut body = Depth {
            gauges: Arc::from(vec![gauge("snowgauge")]),
            cache: Arc::new(Cache::default()) as Arc<dyn SnowCache>,
            store: Arc::clone(&store) as Arc<dyn ReadingStore>,
            clock: Arc::new(TestClock::new(now())),
            attempted: Mutex::default(),
            failing: Mutex::default(),
        };
        body.tick(&cx()).await.expect("a successful occurrence");
        let asked = store.asked();
        assert_eq!(asked.len(), 3, "{asked:#?}");
        assert!(asked[0].starts_with("1m "), "{}", asked[0]);
        assert!(asked[1].starts_with("1h "), "{}", asked[1]);
        assert!(asked[2].starts_with("5m "), "{}", asked[2]);
        // Twice the dip filter's memory before the season's first instant, as context.
        let season = units::season_start(now(), denver()).expect("a real boundary");
        let context = season - chrono::Duration::hours(2 * dips::MEMORY_HOURS);
        assert!(
            asked[1].contains(&format!("since={context} ")),
            "{}",
            asked[1]
        );
        for query in &asked {
            // **The stored depth, not the distance.** This is the assertion that would
            // have caught the read path being switched without the backfill behind it.
            assert!(query.contains("SnowDepth"), "{query}");
            let limit: usize = query
                .rsplit("limit=")
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(usize::MAX);
            assert!(limit > 0 && limit <= PASS_BUCKETS, "{query}");
        }
    }

    /// A gauge with nothing to derive gets no checkpoint, so without a memory of the
    /// attempt every 30-second tick would repeat the season-long read.
    #[tokio::test]
    async fn a_gauge_with_nothing_to_derive_is_retried_once_per_bucket() {
        let store = Arc::new(Series::default());
        let clock = TestClock::new(now());
        let mut body = Depth {
            gauges: Arc::from(vec![gauge("snowgauge")]),
            cache: Arc::new(Cache::default()) as Arc<dyn SnowCache>,
            store: Arc::clone(&store) as Arc<dyn ReadingStore>,
            clock: Arc::new(clock.clone()),
            attempted: Mutex::default(),
            failing: Mutex::default(),
        };
        let depth_reads = || {
            store
                .asked()
                .iter()
                .filter(|q| !q.starts_with("1m "))
                .count()
        };
        body.tick(&cx()).await.expect("a successful occurrence");
        let once = depth_reads();
        assert_eq!(once, 2, "the season, by level: {:#?}", store.asked());
        clock.advance(chrono::Duration::seconds(30));
        body.tick(&cx()).await.expect("a successful occurrence");
        assert_eq!(depth_reads(), once, "not again thirty seconds later");

        clock.advance(chrono::Duration::minutes(5));
        body.tick(&cx()).await.expect("a successful occurrence");
        assert_eq!(depth_reads(), once * 2, "the next bucket is the retry");
    }

    /// Once derived, a tick reads from twice the filter's memory before the checkpoint, at
    /// the 5-minute level alone.
    #[tokio::test]
    async fn a_derived_gauge_reads_from_sixteen_hours_before_its_checkpoint() {
        let cache = Arc::new(Cache::default());
        let through = now() - chrono::Duration::minutes(5);
        cache.counted(through, &[]);
        let store = Arc::new(Series::default());
        let mut body = Depth {
            gauges: Arc::from(vec![gauge("snowgauge")]),
            cache: Arc::clone(&cache) as Arc<dyn SnowCache>,
            store: Arc::clone(&store) as Arc<dyn ReadingStore>,
            clock: Arc::new(TestClock::new(now())),
            attempted: Mutex::default(),
            failing: Mutex::default(),
        };
        body.tick(&cx()).await.expect("a successful occurrence");
        let asked = store.asked();
        assert_eq!(asked.len(), 2, "{asked:#?}");
        let since = through - chrono::Duration::hours(16);
        assert_eq!(
            chrono::Duration::from_std(CONTEXT).ok(),
            Some(through - since)
        );
        assert!(
            asked[1].starts_with(&format!("5m SnowDepth since={since} ")),
            "{}",
            asked[1]
        );
    }

    // -----------------------------------------------------------------------------------
    // The walk across passes: the real body, ticked every five minutes over a seeded series.

    /// Tick `body` every five minutes until the clock reads `until`, handing `each` the
    /// instant of every tick after it has run.
    async fn ticked(
        body: &mut Depth,
        clock: &TestClock,
        until: DateTime<Utc>,
        mut each: impl FnMut(DateTime<Utc>),
    ) {
        loop {
            let at = clock.now();
            body.tick(&cx()).await.expect("a successful occurrence");
            each(at);
            if at >= until {
                return;
            }
            clock.advance(chrono::Duration::minutes(5));
        }
    }

    /// A gauge over `knots`, ticked from the series' first bucket to five minutes after
    /// its last. Returns the cache and the counted total after every tick, by hour.
    async fn lived(five: Vec<MeanBucket>) -> (Arc<Cache>, Vec<(f64, f64)>) {
        let first = five[0].bucket;
        let last = five[five.len() - 1].bucket;
        let cache = Arc::new(Cache::default());
        let clock = TestClock::new(first);
        let mut body = depth_for(
            gauge("snowgauge"),
            Series::default().with(BucketLevel::FiveMinute, five),
            &cache,
            &clock,
        );
        let mut totals = Vec::new();
        ticked(
            &mut body,
            &clock,
            last + chrono::Duration::minutes(5),
            |at| totals.push(((at - first).num_minutes() as f64 / 60.0, cache.counted_mm())),
        )
        .await;
        (cache, totals)
    }

    /// The counted total at the first tick at or after `hour`.
    fn total_at(totals: &[(f64, f64)], hour: f64) -> f64 {
        totals
            .iter()
            .find(|&&(h, _)| h >= hour)
            .map(|&(_, mm)| mm)
            .expect("a tick that late")
    }

    /// **The first bug the review reproduced.** A storm slower than 15 mm in eight hours
    /// was counted live and deleted a day later, by the last pass able to rewrite it: that
    /// pass started eight hours before with no memory of where the rise began.
    #[tokio::test]
    async fn a_slow_storm_stays_counted() {
        // Flat for 12 h, 1.5 mm an hour for 24 h, flat for 72 h.
        let knots = [(0.0, 100.0), (12.0, 100.0), (36.0, 136.0), (108.0, 136.0)];
        let (cache, totals) = lived(ramp(now(), &knots)).await;
        let risen = total_at(&totals, 36.25);
        assert!(
            (risen - 36.0).abs() < 1.0,
            "at the end of the rise: {risen}"
        );
        let settled = cache.counted_mm();
        assert!(
            (settled - 36.0).abs() < 1.0,
            "at the end of the run: {settled}"
        );
        let after: Vec<f64> = totals
            .iter()
            .filter(|&&(h, _)| h >= 36.25)
            .map(|&(_, mm)| mm)
            .collect();
        for pair in after.windows(2) {
            assert!(
                pair[1] > pair[0] - 1.0,
                "it fell from {} to {}",
                pair[0],
                pair[1]
            );
        }
    }

    /// A storm that pauses for longer than a pass can see back is still one walk: the
    /// second burst is counted from the high the first left, not from a new baseline.
    #[tokio::test]
    async fn a_storm_that_pauses_is_counted_once_and_whole() {
        // Flat for 6 h, +30 mm in 3 h, a 12-hour pause, +12 mm in 3 h, flat for 48 h.
        let knots = [
            (0.0, 100.0),
            (6.0, 100.0),
            (9.0, 130.0),
            (21.0, 130.0),
            (24.0, 142.0),
            (72.0, 142.0),
        ];
        let (cache, totals) = lived(ramp(now(), &knots)).await;
        let settled = cache.counted_mm();
        assert!((settled - 42.0).abs() < 0.01, "{settled}");
        let peak = totals.iter().map(|&(_, mm)| mm).fold(0.0, f64::max);
        assert!(peak <= 43.0, "it read {peak} mm on the way");
        assert!(
            (total_at(&totals, 24.25) - 42.0).abs() < 0.01,
            "as soon as it had fallen"
        );
    }

    /// **The second bug the review reproduced.** A dropout as the first reading after a
    /// long gap read as bare ground, and the reading after it as the whole pack falling.
    ///
    /// Ten hours is the gap it was reproduced with. Thirty is the one that needs the walk's
    /// own memory of the pack: by then the checkpoint is inside the gap and nothing a pass
    /// reads says there was ever snow.
    #[tokio::test]
    async fn a_dropout_after_a_gap_counts_nothing() {
        for gap_hours in [10, 30] {
            // 300 mm for 12 h, no readings, one bucket at 1 mm, 300 mm for 48 h.
            let mut values = vec![Some(300.0); 144];
            values.extend(vec![None; gap_hours * 12]);
            values.push(Some(1.0));
            values.extend([Some(300.0); 576]);
            let five = buckets(now(), chrono::Duration::minutes(5), &values);
            let (cache, totals) = lived(five).await;
            for &(hour, mm) in &totals {
                assert!(
                    mm.abs() < 1e-9,
                    "{mm} mm counted at hour {hour}, after {gap_hours} h offline"
                );
            }
            assert!(cache.derivations() > 800, "and it was derived throughout");
            assert_eq!(cache.checkpoint().and_then(|c| c.previous_mm), Some(300.0));
        }
    }

    /// The other side of the same rule: snow that fell on bare ground while the gauge was
    /// offline is counted from zero, and is still counted when the bare ground is days
    /// behind the checkpoint.
    #[tokio::test]
    async fn snow_on_bare_ground_after_a_gap_stays_counted() {
        // Bare for 2 h, 10 h with no readings, 94 mm rising to 219 over 5 h, then flat.
        let mut values = vec![Some(-2.0); 24];
        values.extend([None; 120]);
        values.extend((0..60).map(|i| Some(94.0 + 125.0 * f64::from(i) / 60.0)));
        values.extend([Some(219.0); 900]);
        let five = buckets(now(), chrono::Duration::minutes(5), &values);
        let (cache, totals) = lived(five).await;
        let fallen = total_at(&totals, 17.25);
        assert!(
            (fallen - 219.0).abs() < 0.01,
            "when it had fallen: {fallen}"
        );
        assert!(
            (total_at(&totals, 89.25) - 219.0).abs() < 0.01,
            "72 hours later"
        );
        let settled = cache.counted_mm();
        assert!(
            (settled - 219.0).abs() < 0.01,
            "at the end of the run: {settled}"
        );
        let peak = totals.iter().map(|&(_, mm)| mm).fold(0.0, f64::max);
        assert!(peak < 219.01, "and never more: {peak}");
    }

    /// The owner's gauge, 2026-12-05 to 12-11, as `(instant, depth mm, temperature °F)`.
    fn suncrest() -> Vec<(DateTime<Utc>, Option<f64>, Option<f64>)> {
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
            .collect()
    }

    /// The fixture as a store, and the gauge that reads it.
    fn suncrest_store(with_temps: bool) -> (Series, Gauge) {
        let rows = suncrest();
        let depth = rows
            .iter()
            .map(|&(bucket, mean, _)| MeanBucket { bucket, mean })
            .collect();
        let temps = rows
            .iter()
            .map(|&(bucket, _, mean)| MeanBucket { bucket, mean })
            .collect();
        let series = Series::default()
            .with(BucketLevel::FiveMinute, depth)
            .with_reading("wx", MetricKey::OutTemp, temps);
        let gauge = Gauge {
            reference_temp: with_temps.then(|| ReferenceTemp {
                station: StationKey::new("wx"),
                metric: MetricKey::OutTemp,
            }),
            ..gauge("snowgauge")
        };
        (series, gauge)
    }

    /// **The walk has no seams.** A gauge derived every five minutes for six days and one
    /// derived once, cold, at the end of them hold the same increments: where the passes
    /// happened to fall leaves no mark on what was counted.
    #[tokio::test]
    async fn the_real_history_counts_the_same_however_the_passes_fall() {
        let rows = suncrest();
        let first = rows[0].0;
        let last = rows[rows.len() - 1].0;
        // 2026-12-06 06:00 UTC: the storm is over.
        let storm_over = DateTime::from_timestamp(1_796_536_800, 0).expect("valid");
        let day = chrono::Duration::hours(24);
        for with_temps in [true, false] {
            // Lived: a tick every five minutes, from the first reading to the last.
            let lived = Arc::new(Cache::default());
            let (series, gauge) = suncrest_store(with_temps);
            let clock = TestClock::new(first);
            let mut body = depth_for(gauge, series, &lived, &clock);
            let mut written = 0;
            let mut quiet_ticks = 0;
            ticked(&mut body, &clock, last, |at| {
                let patches = lived.patches();
                let newest = lived.rows().last().map(|&(at, _)| at);
                if newest.is_some_and(|newest| at - newest > day) {
                    assert_eq!(patches.len(), written + 1, "a patch every tick, at {at}");
                    let patch = patches[patches.len() - 1];
                    assert_eq!(patch.last24, Some(0.0), "at {at} (temps: {with_temps})");
                    assert_eq!(patch.storm, Some(0.0), "at {at} (temps: {with_temps})");
                    quiet_ticks += 1;
                }
                written = patches.len();
            })
            .await;
            assert!(
                quiet_ticks > 1_000,
                "most of the week is quiet: {quiet_ticks}"
            );

            // Cold: one tick at the last reading, with nothing stored.
            let cold = Arc::new(Cache::default());
            let (series, gauge) = suncrest_store(with_temps);
            let mut body = depth_for(gauge, series, &cold, &TestClock::new(last));
            body.tick(&cx()).await.expect("a successful occurrence");

            let (lived_rows, cold_rows) = (lived.rows(), cold.rows());
            assert_eq!(
                lived_rows.iter().map(|&(at, _)| at).collect::<Vec<_>>(),
                cold_rows.iter().map(|&(at, _)| at).collect::<Vec<_>>(),
                "the same instants (temps: {with_temps})"
            );
            for (&(at, a), &(_, b)) in lived_rows.iter().zip(&cold_rows) {
                assert!((a - b).abs() < 0.01, "{a} mm lived, {b} mm cold, at {at}");
            }
            assert_eq!(
                lived.checkpoint(),
                cold.checkpoint(),
                "and the same checkpoint"
            );
            assert_eq!(
                lived.estimates(),
                cold.estimates(),
                "and the same chart line"
            );

            let total = lived.counted_mm();
            assert!(
                (290.0..=315.0).contains(&total),
                "storm total {total} mm (temps: {with_temps})"
            );
            assert!(
                lived_rows.iter().all(|&(at, _)| at <= storm_over),
                "counted after the storm (temps: {with_temps})"
            );
        }
    }

    /// A checkpoint ahead of the clock (a clock that was wrong when it was stored) does not
    /// stop the derivation being attempted, is never moved back, and is resumed from once
    /// the clock has passed it.
    #[tokio::test]
    async fn a_checkpoint_in_the_future_does_not_stop_the_derivation() {
        let ahead = now() + chrono::Duration::hours(30);
        let cache = Arc::new(Cache::default());
        cache.checkpointed(WalkCheckpoint {
            at: ahead,
            baseline_mm: Some(100.0),
            previous_mm: Some(100.0),
            counting: false,
        });
        // 100 mm for four days, with a 50 mm step two hours after the checkpoint.
        let mut values = vec![Some(100.0); 12 * 44];
        values.extend([Some(150.0); 12 * 52]);
        let five = buckets(
            now() - chrono::Duration::hours(12),
            chrono::Duration::minutes(5),
            &values,
        );
        let clock = TestClock::new(now());
        let mut body = depth_for(
            gauge("snowgauge"),
            Series::default().with(BucketLevel::FiveMinute, five),
            &cache,
            &clock,
        );
        let mut ticks = 0;
        ticked(
            &mut body,
            &clock,
            now() + chrono::Duration::hours(29),
            |_| {
                ticks += 1;
                let stored = cache.checkpoint().expect("still there");
                assert_eq!(stored.at, ahead, "not moved back");
                assert_eq!(stored.previous_mm, Some(100.0));
            },
        )
        .await;
        assert_eq!(cache.derivations(), ticks, "attempted on every bucket");
        assert_eq!(cache.patches().len(), ticks, "and the totals were written");
        assert_eq!(cache.patches()[ticks - 1].last24, Some(0.0));

        // Once the clock is past it, the walk goes on from where the checkpoint left it.
        clock.advance(chrono::Duration::hours(4));
        body.tick(&cx()).await.expect("a successful occurrence");
        assert!(
            (cache.counted_mm() - 50.0).abs() < 0.01,
            "{}",
            cache.counted_mm()
        );
        clock.advance(chrono::Duration::hours(30));
        body.tick(&cx()).await.expect("a successful occurrence");
        let stored = cache.checkpoint().expect("still there");
        assert!(stored.at > ahead, "and the checkpoint moves on");
        assert_eq!(stored.previous_mm, Some(150.0));
        assert!((cache.counted_mm() - 50.0).abs() < 0.01);
    }

    /// A reference thermometer that cannot be read fails the occurrence, and the depth and
    /// the rate are written all the same: neither depends on the snowfall.
    #[tokio::test]
    async fn a_failed_derivation_still_writes_the_depth_and_the_rate() {
        let minutes = buckets(
            now() - chrono::Duration::minutes(59),
            chrono::Duration::minutes(1),
            &(0..60)
                .map(|i| Some(if i < 30 { 200.0 } else { 254.0 }))
                .collect::<Vec<_>>(),
        );
        let minutes_for_rate = minutes.clone();
        let series = Series {
            broken_readings: true,
            ..Series::default()
        }
        .with(BucketLevel::Minute, minutes)
        .with(BucketLevel::FiveMinute, ramp(now(), &STORM));
        let referenced = Gauge {
            reference_temp: Some(ReferenceTemp {
                station: StationKey::new("wx"),
                metric: MetricKey::OutTemp,
            }),
            ..gauge("snowgauge")
        };
        let cache = Arc::new(Cache::default());
        let clock = TestClock::new(now());
        let mut body = depth_for(referenced, series, &cache, &clock);
        let e = body
            .tick(&cx())
            .await
            .expect_err("the thermometer's read failed");
        assert!(matches!(e, ComponentError::Tick { .. }), "{e:?}");
        assert!(e.to_string().contains("snowgauge"), "{e}");

        let patch = cache.only_patch();
        assert_eq!(patch.depth, Some(10.0));
        assert_eq!(
            patch.fall_rate,
            rate(&minutes_for_rate, now()),
            "ungated: there are no current increments to gate it on"
        );
        assert!(patch.fall_rate.is_some_and(|r| r > 0.0));
        assert!(patch.source_through.is_some());
        assert_eq!(patch.last24, None, "never derived, so no total is claimed");
        assert_eq!(cache.derivations(), 0);

        // With increments already stored, the totals over them are still written.
        cache.counted(
            now() - chrono::Duration::hours(30),
            &[(now() - chrono::Duration::hours(2), 50.8)],
        );
        clock.advance(chrono::Duration::minutes(5));
        body.tick(&cx())
            .await
            .expect_err("the thermometer's read failed");
        let patch = cache.patches()[1];
        assert_eq!(patch.depth, Some(10.0));
        assert_eq!(patch.last24, Some(2.0));
        assert_eq!(cache.derivations(), 0, "and nothing was replaced");
    }

    /// Four windows per gauge, each written — including an empty one, which is what removes the
    /// bands the last pass found.
    #[tokio::test]
    async fn the_event_pass_writes_every_chart_range() {
        let cache = Arc::new(Cache::default());
        let mut body = Events {
            gauges: Arc::from(vec![gauge("snowgauge")]),
            cache: Arc::clone(&cache) as Arc<dyn SnowCache>,
            store: Arc::new(Series::default()) as Arc<dyn ReadingStore>,
            clock: Arc::new(TestClock::new(now())),
        };
        body.tick(&cx()).await.expect("a successful occurrence");
        let written = cache.events.lock().expect("not poisoned").clone();
        let ranges: Vec<u32> = written.iter().map(|(hours, _)| *hours).collect();
        assert_eq!(ranges, vec![24, 72, 168, 744]);
        for (hours, events) in &written {
            assert!(events.is_empty(), "{hours} h had no readings");
        }
    }

    /// A storm in the window is written as contributing events, and only the two classes that
    /// contribute are stored — which is what the table's own `CHECK` ties to the column.
    #[tokio::test]
    async fn a_storm_is_written_as_contributing_events_only() {
        // Twelve hours of hourly buckets with a 150 mm accumulation in the middle, long enough
        // for the 72-hour window's hour level to see it.
        let mut values: Vec<Option<f64>> = vec![Some(1.0); 24];
        for (i, value) in values.iter_mut().enumerate().skip(8).take(8) {
            *value = Some(1.0 + 20.0 * f64::from(i as i32 - 7));
        }
        for value in values.iter_mut().skip(16) {
            *value = Some(161.0);
        }
        let hourly = buckets(
            now() - chrono::Duration::hours(24),
            chrono::Duration::hours(1),
            &values,
        );
        let cache = Arc::new(Cache::default());
        let mut body = Events {
            gauges: Arc::from(vec![gauge("snowgauge")]),
            cache: Arc::clone(&cache) as Arc<dyn SnowCache>,
            store: Arc::new(Series::default().with(BucketLevel::Hour, hourly))
                as Arc<dyn ReadingStore>,
            clock: Arc::new(TestClock::new(now())),
        };
        body.tick(&cx()).await.expect("a successful occurrence");
        let written = cache.events.lock().expect("not poisoned").clone();
        let seventy_two = written
            .iter()
            .find(|(hours, _)| *hours == 72)
            .map(|(_, events)| events.clone())
            .expect("the 72-hour range");
        assert!(!seventy_two.is_empty(), "the storm was detected");
        // The detected accumulation is the storm's, which is the behaviour. (Asserting
        // `class.contributes()` and `accumulation_mm.is_some()` here would restate the
        // `.filter()` that produced the collection, and `end >= start` would restate
        // `pelt::classify`'s own guard -- all three are the code under test's conditions
        // rather than its answers. The table's `CHECK` is what holds them, and `db-tests`
        // is where a violation would surface.)
        let detected: f32 = seventy_two
            .iter()
            .filter_map(|event| event.accumulation_mm)
            .sum();
        assert!(
            (120.0..=170.0).contains(&detected),
            "about the 160 mm that fell: {detected} from {seventy_two:#?}"
        );
        // And every band lies inside the window it was detected for.
        let since = now() - chrono::Duration::days(4);
        for event in &seventy_two {
            assert!(
                event.start >= since && event.end <= now(),
                "{event:?} is outside the 72-hour window's four days"
            );
        }
    }

    /// The totals a gauge with these increments, its checkpoint at [`now`], is served.
    async fn snowfall_of(gauge: Gauge, rows: &[(DateTime<Utc>, f32)]) -> SnowPatch {
        let cache = Arc::new(Cache::default());
        cache.counted(now(), rows);
        depth_body(Series::default(), cache)
            .snowfall(&gauge, now())
            .await
            .expect("a successful read")
            .0
    }

    /// **It stops at the season boundary**, which is the whole reason the amount carries an
    /// instant the operator never typed. A correction entered last season is not this
    /// season's snow, and a permanent constant would have gone on inflating every total
    /// after it until somebody remembered the setting existed.
    #[tokio::test]
    async fn an_adjustment_from_a_previous_season_is_not_counted() {
        let season = units::season_start(now(), denver()).expect("a real boundary");
        let stale = SeasonAdjustment {
            amount_mm: 12.0 * units::MM_PER_INCH,
            // One day before this season began: last season's correction.
            set_at: season - chrono::Duration::days(1),
        };
        assert_eq!(
            stale.within(season),
            None,
            "outside the season being totalled"
        );
        let patch = snowfall_of(
            Gauge {
                season_adjustment: Some(stale),
                ..gauge("snowgauge")
            },
            &[(season + chrono::Duration::days(20), 254.0)],
        )
        .await;
        assert_eq!(patch.season, Some(10.0), "the measured total, untouched");
    }

    /// **The boundary itself belongs to the season it opens.** `within` is `>=`, and the
    /// instant that decides it is a season start computed in the station's own zone — so an
    /// adjustment stamped at exactly local midnight on 1 October counts toward the season
    /// beginning then and not the one ending. One second earlier it does not. Asserted
    /// because the two sides of this comparison are a configuration write and a calendar
    /// boundary, and nothing else in the file pins which way the equal case falls.
    #[test]
    fn the_season_boundary_instant_counts_toward_the_season_it_opens() {
        let season = units::season_start(now(), denver()).expect("a real boundary");
        let at = |set_at| SeasonAdjustment {
            amount_mm: 50.0,
            set_at,
        };
        assert_eq!(at(season).within(season), Some(50.0), "the boundary itself");
        assert_eq!(
            at(season + chrono::Duration::seconds(1)).within(season),
            Some(50.0),
            "after it"
        );
        assert_eq!(
            at(season - chrono::Duration::seconds(1)).within(season),
            None,
            "one second before the season opened is the previous season"
        );
    }

    /// A gauge deployed late has **nothing counted in this season at all** — which is
    /// exactly the case the correction exists for, so it must be the whole of the total
    /// rather than discarded beside a zero.
    #[tokio::test]
    async fn an_adjustment_is_the_total_when_nothing_has_been_measured_yet() {
        let season = units::season_start(now(), denver()).expect("a real boundary");
        let corrected = Gauge {
            season_adjustment: Some(SeasonAdjustment {
                amount_mm: 12.0 * units::MM_PER_INCH,
                set_at: season + chrono::Duration::days(3),
            }),
            ..gauge("snowgauge")
        };
        // Snowfall was counted, and all of it predates this season.
        let patch = snowfall_of(
            corrected.clone(),
            &[(season - chrono::Duration::days(40), 127.0)],
        )
        .await;
        assert_eq!(patch.season, Some(12.0));

        // And for a gauge that has never been derived the adjustment is still an answer,
        // because it does not depend on the sensor: the correction is entered before the
        // gauge has produced anything. It is the only column written.
        let empty = Arc::new(Cache::default());
        let patch = depth_body(Series::default(), empty)
            .snowfall(&corrected, now())
            .await
            .expect("a successful read")
            .0;
        assert_eq!(
            patch,
            SnowPatch {
                season: Some(12.0),
                ..SnowPatch::NOTHING
            }
        );
    }

    /// The tenth-of-an-inch serving floor applies **once, to the sum**.
    #[tokio::test]
    async fn the_serving_threshold_applies_to_the_sum_and_not_to_each_half() {
        let season = units::season_start(now(), denver()).expect("a real boundary");
        let with = |inches: f64| Gauge {
            season_adjustment: Some(SeasonAdjustment {
                amount_mm: inches * units::MM_PER_INCH,
                set_at: season + chrono::Duration::days(2),
            }),
            ..gauge("snowgauge")
        };
        let counted = |inches: f64| {
            [(
                season + chrono::Duration::days(1),
                (inches * units::MM_PER_INCH) as f32,
            )]
        };
        // **The discriminating case**: two sub-threshold halves that sum ABOVE the
        // threshold. One sum, one threshold: 0.12 in rounds to 0.1. Thresholding each half
        // first would zero both and answer 0.0.
        let patch = snowfall_of(with(0.06), &counted(0.06)).await;
        assert_eq!(patch.season, Some(0.1));

        // And genuinely-negligible halves are still nothing.
        let patch = snowfall_of(with(0.02), &counted(0.02)).await;
        assert_eq!(patch.season, Some(0.0), "0.04 in is under the threshold");
    }

    /// An edited amount restarts the components that serve the number, so an operator who
    /// enters a missed storm does not watch an unchanged total for fifteen minutes and
    /// enter it again.
    #[test]
    fn changing_the_adjustment_changes_the_digest() {
        let plain = gauge("snowgauge");
        let mut corrected = gauge("snowgauge");
        corrected.season_adjustment = Some(SeasonAdjustment {
            amount_mm: 300.0,
            set_at: now(),
        });
        assert_ne!(
            digest_of(std::slice::from_ref(&plain)),
            digest_of(std::slice::from_ref(&corrected))
        );
        // And the same amount is the same digest, so a reconfiguration that changed
        // nothing does not restart anything.
        assert_eq!(
            digest_of(std::slice::from_ref(&corrected)),
            digest_of(std::slice::from_ref(&corrected))
        );
        assert_eq!(
            digest_of(std::slice::from_ref(&plain)),
            digest_of(std::slice::from_ref(&plain))
        );
    }

    /// Naming a thermometer, or another of its readings, restarts the components: the
    /// totals are a function of which temperatures the dip filter is shown.
    #[test]
    fn changing_the_reference_thermometer_changes_the_digest() {
        let plain = gauge("snowgauge");
        let with = |metric| Gauge {
            reference_temp: Some(ReferenceTemp {
                station: StationKey::new("wx"),
                metric,
            }),
            ..gauge("snowgauge")
        };
        let out_temp = with(MetricKey::OutTemp);
        let extra = with(MetricKey::ExtraTemp1);
        let digest = |g: &Gauge| digest_of(std::slice::from_ref(g));
        assert_ne!(digest(&plain), digest(&out_temp), "a thermometer was named");
        assert_ne!(digest(&out_temp), digest(&extra), "another of its readings");
        assert_eq!(digest(&out_temp), digest(&with(MetricKey::OutTemp)), "pure");
    }

    /// **The Critical the review found.** A gauge whose history is older than the 5-minute
    /// level's 14-day retention still gets a season total, because the cold start reads the
    /// hour level for that part.
    ///
    /// Without the bands, a node commissioned in February reads `observations_5m` from
    /// 1 October, finds nothing before the retention horizon, counts nothing there, and
    /// `snowseason` reports the newest fortnight -- 3" instead of 60" -- until the next
    /// October, because the incremental path never looks back past its checkpoint again.
    #[tokio::test]
    async fn a_season_older_than_the_five_minute_retention_is_still_counted() {
        let season = units::season_start(now(), denver()).expect("a real boundary");
        // Hourly buckets from the season's start to a fortnight ago: a hundred millimetres
        // accumulating. Nothing at the 5-minute level at all, which is what retention
        // leaves behind.
        let hours = (now() - season).num_hours() - 14 * 24;
        let hourly = buckets(
            season,
            chrono::Duration::hours(1),
            &(0..hours)
                .map(|i| Some(100.0 * i as f64 / hours as f64))
                .collect::<Vec<_>>(),
        );
        let cache = Arc::new(Cache::default());
        let mut body = depth_body(
            Series::default().with(BucketLevel::Hour, hourly),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        let patch = cache.only_patch();
        assert_eq!(
            patch.season,
            Some(3.9),
            "the whole season, not the retained fortnight"
        );
        assert_eq!(patch.last72, Some(0.0), "and none of it lately");
    }

    /// **`snowtoday` must fall back to zero on a snow-free day.** A gauge reporting bare
    /// ground all day produces no *kept* depth, because the bare-ground filter drops every
    /// bucket -- and an empty filtered series must not be read as "unknown", or yesterday's
    /// total is served for ever.
    #[tokio::test]
    async fn a_snow_free_day_reports_no_new_snow_rather_than_yesterdays() {
        // Buckets since midnight, every one a depth within the 2 mm bare-ground threshold,
        // which `depths_from` keeps as zeros.
        let five = buckets(
            midnight(),
            chrono::Duration::minutes(5),
            &[Some(1.0), Some(0.0), Some(0.5), Some(1.0)],
        );
        let minutes = buckets(
            now() - chrono::Duration::minutes(1),
            chrono::Duration::minutes(1),
            &[Some(1.0)],
        );
        let cache = Arc::new(Cache::default());
        let mut body = depth_body(
            Series::default()
                .with(BucketLevel::FiveMinute, five)
                .with(BucketLevel::Minute, minutes),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        let patch = cache.only_patch();
        assert_eq!(
            patch.today,
            Some(0.0),
            "the gauge reported, and it reported no snow"
        );
        // And the contrast: a window the gauge reported nothing in is still unknown.
        let silent = Arc::new(Cache::default());
        let mut body = depth_body(
            Series::default().with(
                BucketLevel::FiveMinute,
                buckets(midnight(), chrono::Duration::minutes(5), &[None, None]),
            ),
            Arc::clone(&silent),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        assert!(
            silent.patches().is_empty(),
            "nothing reported, so nothing is claimed"
        );
    }

    /// **`snowseason` must fall back to zero on 1 October.** Every increment is suddenly
    /// older than the new season's boundary, and an unconditional "unknown" would leave last
    /// season's total on a frozen response for the whole of October.
    #[tokio::test]
    async fn the_first_day_of_a_season_reports_no_snow_rather_than_last_seasons() {
        let season = units::season_start(now(), denver()).expect("a real boundary");
        // Snowfall that is entirely in the PREVIOUS season.
        let patch = snowfall_of(
            gauge("snowgauge"),
            &[(season - chrono::Duration::days(30), 1219.2)],
        )
        .await;
        assert_eq!(patch.season, Some(0.0), "a new season has had no snow yet");
        // And the contrast: a gauge never derived is still unknown.
        let fresh = Arc::new(Cache::default());
        let patch = depth_body(Series::default(), fresh)
            .snowfall(&gauge("snowgauge"), now())
            .await
            .expect("a successful read")
            .0;
        assert_eq!(patch, SnowPatch::NOTHING);
    }
}
