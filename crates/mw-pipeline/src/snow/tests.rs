//! The plan, and the four bodies against a recording store.
//!
//! The seams are the two capability handle traits, which is what `ci/layers.toml`'s ban on
//! `sqlx` and `mw-store` in this crate buys: every one of the seven numbers is asserted
//! against a constructed bucket series, with no database anywhere. Go's equivalent
//! arithmetic is four PL/pgSQL functions reachable only through a live TimescaleDB, which
//! is why none of it has a test today.

use std::collections::BTreeMap;
use std::sync::Mutex;

use mw_component::{Access, DepthEstimate, EstimateWindow, SnowIncrement, SnowTotals, Strength};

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
    asked: Mutex<Vec<String>>,
    broken: bool,
}

impl Series {
    fn with(mut self, level: BucketLevel, buckets: Vec<MeanBucket>) -> Self {
        self.by_level.insert(level.as_str(), buckets);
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
        let Some(buckets) = self.by_level.get(q.level.as_str()) else {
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

/// One `replace_estimates` call: the window it replaced and how many rows it wrote.
type Replacement = (DateTime<Utc>, Option<DateTime<Utc>>, usize);

/// A `SnowCache` that holds estimates in memory and records what it was told to write.
#[derive(Debug, Default)]
struct Cache {
    estimates: Mutex<BTreeMap<DateTime<Utc>, f32>>,
    patches: Mutex<Vec<SnowPatch>>,
    events: Mutex<Vec<(u32, Vec<SnowEvent>)>>,
    replacements: Mutex<Vec<Replacement>>,
    increments: Mutex<BTreeMap<DateTime<Utc>, f32>>,
    through: Mutex<Option<DateTime<Utc>>>,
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

    fn seed(&self, from: DateTime<Utc>, count: usize, depth_in: f32) {
        let mut estimates = self.estimates.lock().expect("not poisoned");
        for i in 0..count {
            estimates.insert(from + chrono::Duration::minutes(5 * i as i64), depth_in);
        }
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

    fn newest_estimate<'a>(
        &'a self,
        _station: &'a StationKey,
    ) -> BoxFuture<'a, Result<Option<DepthEstimate>, StoreError>> {
        let newest = self
            .estimates
            .lock()
            .expect("not poisoned")
            .iter()
            .next_back()
            .map(|(&bucket, &depth_in)| DepthEstimate { bucket, depth_in });
        Box::pin(async move { Ok(newest) })
    }

    fn estimate_before<'a>(
        &'a self,
        _station: &'a StationKey,
        at: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<Option<DepthEstimate>, StoreError>> {
        let before = self
            .estimates
            .lock()
            .expect("not poisoned")
            .range(..at)
            .next_back()
            .map(|(&bucket, &depth_in)| DepthEstimate { bucket, depth_in });
        Box::pin(async move { Ok(before) })
    }

    fn replace_estimates<'a>(
        &'a self,
        _station: &'a StationKey,
        from: DateTime<Utc>,
        until: Option<DateTime<Utc>>,
        rows: &'a [DepthEstimate],
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        self.replacements
            .lock()
            .expect("not poisoned")
            .push((from, until, rows.len()));
        let mut estimates = self.estimates.lock().expect("not poisoned");
        // The window, not the tail: a coarse backfill phase must not delete the finer
        // estimates of the phases after it, which is what the bound exists for.
        estimates.retain(|&bucket, _| bucket < from || until.is_some_and(|end| bucket >= end));
        for row in rows {
            estimates.insert(row.bucket, row.depth_in);
        }
        Box::pin(async { Ok(()) })
    }

    fn increments_through<'a>(
        &'a self,
        _station: &'a StationKey,
    ) -> BoxFuture<'a, Result<Option<DateTime<Utc>>, StoreError>> {
        let through = *self.through.lock().expect("not poisoned");
        Box::pin(async move { Ok(through) })
    }

    fn replace_increments<'a>(
        &'a self,
        _station: &'a StationKey,
        from: DateTime<Utc>,
        through: DateTime<Utc>,
        rows: &'a [SnowIncrement],
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        let mut increments = self.increments.lock().expect("not poisoned");
        increments.retain(|&at, _| at < from);
        for row in rows {
            increments.insert(row.at, row.amount_mm);
        }
        *self.through.lock().expect("not poisoned") = Some(through);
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

    fn estimate_window<'a>(
        &'a self,
        _station: &'a StationKey,
        from: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<Option<EstimateWindow>, StoreError>> {
        let estimates = self.estimates.lock().expect("not poisoned");
        let window =
            estimates
                .range(from..)
                .fold(
                    None::<EstimateWindow>,
                    |acc, (&bucket, &depth_in)| match acc {
                        None => Some(EstimateWindow {
                            first_at: bucket,
                            first_in: depth_in,
                            min_in: depth_in,
                            max_in: depth_in,
                        }),
                        Some(mut w) => {
                            w.min_in = w.min_in.min(depth_in);
                            w.max_in = w.max_in.max(depth_in);
                            Some(w)
                        }
                    },
                );
        Box::pin(async move { Ok(window) })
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

// ---------------------------------------------------------------------------------------
// The plan.

/// Three shared components and one season total per gauge — §4.3's four rows, with the
/// `Calendar` one per-station because a station's zone is.
#[test]
fn one_gauge_is_three_shared_components_and_one_season_total() {
    let mut out = Vec::new();
    register(&Cfg::default(), &mut out).expect("a plannable configuration");
    let ids: Vec<&str> = out.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "snow:depth",
            "snow:smoothing",
            "snow:events",
            "snow:season:snowgauge",
        ]
    );
}

/// Two gauges share the three iterating components and get one season total each — which is
/// `window:rollup`'s shape, with `rain:rollover:<station>`'s exception for the `Calendar`.
#[test]
fn two_gauges_share_three_components_and_have_two_season_totals() {
    let cfg = Cfg {
        stations: vec![gauge_row("snowgauge"), gauge_row("summit")],
        ..Cfg::default()
    };
    let mut out = Vec::new();
    register(&cfg, &mut out).expect("a plannable configuration");
    let ids: Vec<&str> = out.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "snow:depth",
            "snow:smoothing",
            "snow:events",
            "snow:season:snowgauge",
            "snow:season:summit",
        ]
    );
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
    assert_eq!(
        ids,
        vec![
            "snow:depth",
            "snow:smoothing",
            "snow:events",
            "snow:season:uncalibrated",
            "snow:season:snowgauge",
        ],
        "a season total for each, in the order the stations are configured"
    );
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
    for id in ["snow:smoothing", "snow:events"] {
        assert!(
            matches!(
                trigger(id),
                Trigger::Every { period, deadline, .. }
                    if period == SLOW_PERIOD && deadline == SLOW_DEADLINE
            ),
            "{id}"
        );
    }
    let Trigger::Calendar {
        spec,
        tz,
        misfire,
        deadline,
    } = trigger("snow:season:snowgauge")
    else {
        panic!("the season total is not a Calendar");
    };
    assert_eq!(spec, CronSpec::daily_at(SEASON_AT));
    assert_eq!(
        tz,
        TzSource::Station {
            station: StationKey::new("snowgauge"),
            zone: Some(denver()),
        }
    );
    assert_eq!(misfire, Misfire::DEFAULT);
    assert_eq!(deadline, SEASON_DEADLINE);
}

/// `SnowCache` **H W** and `ReadingStore` **H** — §4.3's table. The season total declares
/// only the first, because it is the only handle it resolves.
#[test]
fn the_needs_are_the_tables_and_the_season_total_declares_only_what_it_uses() {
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
        let reads_store = spec
            .requires
            .iter()
            .any(|n| n.capability == Capability::ReadingStore);
        if spec.id.as_str().starts_with(SEASON_PREFIX) {
            assert!(
                !reads_store,
                "the season total reads the estimate series through SnowCache alone"
            );
            assert_eq!(spec.requires.len(), 1);
        } else {
            assert!(reads_store, "{} reads buckets", spec.id);
            assert_eq!(spec.requires.len(), 2);
        }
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
// snow:smoothing.

fn smoothing_body(series: Series, cache: Arc<Cache>) -> Smoothing {
    Smoothing {
        gauges: Arc::from(vec![gauge("snowgauge")]),
        cache: cache as Arc<dyn SnowCache>,
        store: Arc::new(series) as Arc<dyn ReadingStore>,
        clock: Arc::new(TestClock::new(now())),
    }
}

// ---------------------------------------------------------------------------------------
// snow:events.

// ---------------------------------------------------------------------------------------
// snow:season.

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

/// One pass of the smoother stays under the store's own row cap, and the backfill's phases
/// together cover a whole season at levels the schema still has.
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
            // One pass per phase, which is what `MAX_PASSES = 8` is slack on.
            let buckets = horizon.as_secs() / level.span().as_secs();
            assert!(
                buckets <= (PASS_BUCKETS * MAX_PASSES) as u64,
                "{level}'s phase is {buckets} buckets, over the {} a tick can read",
                PASS_BUCKETS * MAX_PASSES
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
    // the one the steady state uses and one pass of it is a week.
    assert_eq!(BACKFILL[0].0, BucketLevel::FiveMinute);
    assert_eq!(BACKFILL[BACKFILL.len() - 1].1, Duration::MAX);
    const _: () = assert!(
        PASS_BUCKETS <= 10_000,
        "a pass must stay under mw_store::reader::MAX_ROWS, or a backfill is silently \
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
/// **Nothing excluded here is a concurrency model.** These four components hold no
/// lock-free state of their own: each tick reads a bucket series and writes a cache row
/// through a capability handle, and every shared datum is behind the store's own pool. What
/// they are is `async` because the handles are, which is a property of the seam and not of
/// the arithmetic -- and the arithmetic, which is the part worth modelling, is in
/// `super::threshold`, `super::smoothing`, `super::pelt` and `super::units`, all of which
/// are synchronous and all of which run under loom.
#[cfg(not(loom))]
mod driven {
    use super::*;

    /// The four columns `snow:depth` owns, and only those four.
    #[tokio::test]
    async fn the_depth_refresh_writes_its_four_columns_and_no_others() {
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
        assert_eq!(patch.today, Some(2.4), "60 mm since midnight");
        assert_eq!(
            patch.storm, None,
            "no hourly buckets were seeded, so the storm total is unknown rather than zero"
        );
        assert!(patch.fall_rate.is_some(), "both rate samples were present");
        assert!(patch.source_through.is_some());
        // The columns the other three components own are untouched.
        assert_eq!(patch.last24, None);
        assert_eq!(patch.last72, None);
        assert_eq!(patch.season, None);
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

    /// Snow that fell on bare ground while the gauge was offline counts in the storm total
    /// (2026-12-05: bare at 08:17, 94 mm when readings resumed at 17:44).
    #[tokio::test]
    async fn the_storm_total_counts_snow_that_fell_on_bare_ground() {
        let hourly = buckets(
            now() - chrono::Duration::hours(12),
            chrono::Duration::hours(1),
            &[
                Some(-2.0),
                Some(-3.0),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(94.0),
            ],
        );
        let cache = Arc::new(Cache::default());
        let mut body = depth_body(
            Series::default().with(BucketLevel::Hour, hourly),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        assert_eq!(cache.only_patch().storm, Some(3.7));
    }

    /// An hour-long dropout under snow becomes the storm window's first bucket a day later.
    /// The bucket before the window says snow was on the ground, so nothing is counted.
    #[tokio::test]
    async fn a_dropout_at_the_start_of_the_storm_window_counts_nothing() {
        let hourly = buckets(
            now() - chrono::Duration::hours(25),
            chrono::Duration::hours(1),
            &[Some(300.0), Some(1.0), Some(300.0), Some(300.0)],
        );
        let cache = Arc::new(Cache::default());
        let mut body = depth_body(
            Series::default().with(BucketLevel::Hour, hourly),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        assert_eq!(cache.only_patch().storm, Some(0.0));
    }

    /// The storm total is the stored depth series, walked by the quick rule.
    ///
    /// **What this test used to be about.** `calculate_storm_snowfall` carries
    /// `base_dist := 1798.0; -- TODO: Pass this as parameter from application`, so under Go
    /// every station's storm total was computed against the owner's own gauge height; this
    /// asserted that the *station's* base distance was used instead. There is no base
    /// distance in this path any more -- the gauge subtracts its own, in NVRAM -- so what is
    /// left to assert is the walk itself over the depths the column holds, and the bucket
    /// that used to prove the station's number was read now proves the bare-ground filter
    /// still drops a dropout under snow.
    #[tokio::test]
    async fn the_storm_total_is_computed_from_the_stored_depth() {
        // Hourly buckets of **stored depth**, where this used to seed distances and subtract a
        // configured base: flat at 200 mm, then a step to 300 -- a hundred millimetres, which
        // the quick rule counts whole.
        let hourly = buckets(
            now() - chrono::Duration::hours(23),
            chrono::Duration::hours(1),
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
                .with(BucketLevel::Hour, hourly)
                .with(BucketLevel::Minute, minutes),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        let patch = cache.only_patch();
        // 200 -> 300 is a 100 mm step: 3.9 inches. The dropped 1 mm contributes nothing.
        assert_eq!(patch.storm, Some(3.9));
    }

    /// The reads are the three levels and nothing else, each bounded.
    #[tokio::test]
    async fn the_depth_refresh_reads_three_levels_with_bounded_limits() {
        let series = Series::default();
        let store = Arc::new(series);
        let mut body = Depth {
            gauges: Arc::from(vec![gauge("snowgauge")]),
            cache: Arc::new(Cache::default()) as Arc<dyn SnowCache>,
            store: Arc::clone(&store) as Arc<dyn ReadingStore>,
            clock: Arc::new(TestClock::new(now())),
        };
        body.tick(&cx()).await.expect("a successful occurrence");
        let asked = store.asked();
        assert_eq!(asked.len(), 3, "{asked:#?}");
        assert!(asked[0].starts_with("1m "), "{}", asked[0]);
        assert!(asked[1].starts_with("5m "), "{}", asked[1]);
        assert!(asked[2].starts_with("1h "), "{}", asked[2]);
        for query in &asked {
            // **The stored depth, not the distance.** This is the assertion that would
            // have caught the read path being switched without the backfill behind it.
            assert!(query.contains("SnowDepth"), "{query}");
            let limit: usize = query
                .rsplit("limit=")
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(usize::MAX);
            // 25 hours of 5-minute buckets, plus the six read before the window as context.
            assert!(limit > 0 && limit <= 301 + 6, "{query}");
        }
    }

    /// The first pass for a gauge backfills from the season's first instant and writes the
    /// estimate series, then reads the totals off it.
    #[tokio::test]
    async fn the_first_smoothing_pass_backfills_from_the_season_start() {
        // Twelve hours of five-minute buckets ending now: a hundred millimetres accumulating.
        let count = 144;
        let values: Vec<Option<f64>> = (0..count)
            .map(|i| Some(100.0 * f64::from(i) / f64::from(count)))
            .collect();
        let five = buckets(
            now() - chrono::Duration::hours(12),
            chrono::Duration::minutes(5),
            &values,
        );
        let cache = Arc::new(Cache::default());
        let store = Arc::new(Series::default().with(BucketLevel::FiveMinute, five));
        let mut body = Smoothing {
            gauges: Arc::from(vec![gauge("snowgauge")]),
            cache: Arc::clone(&cache) as Arc<dyn SnowCache>,
            store: Arc::clone(&store) as Arc<dyn ReadingStore>,
            clock: Arc::new(TestClock::new(now())),
        };
        body.tick(&cx()).await.expect("a successful occurrence");

        let replacements = cache.replacements.lock().expect("not poisoned").clone();
        // Two phases, one pass each: the hourly level from the season's first instant to
        // the 5-minute level's retention horizon, then the 5-minute level to now.
        // `BACKFILL` has why the phases exist.
        assert_eq!(replacements.len(), 2, "{replacements:?}");
        let season = units::season_start(now(), denver()).expect("a real boundary");
        assert_eq!(
            replacements[0].0, season,
            "the coarse phase starts at the season"
        );
        // **Each phase's delete is bounded above**, so the coarse one cannot erase the fine
        // one's estimates.
        assert!(
            replacements[0].1.is_some(),
            "the coarse phase is bounded: {replacements:?}"
        );
        assert!(replacements[1].0 > season, "the fine phase starts later");
        let written: usize = replacements.iter().map(|(_, _, rows)| rows).sum();
        assert!(written > 100, "it wrote the series: {written} rows");
        // The reads went to the two levels `BACKFILL` names, coarsest first.
        let levels: Vec<String> = store
            .asked()
            .iter()
            .filter_map(|q| q.split(' ').next().map(str::to_string))
            .collect();
        assert_eq!(levels, vec!["1h", "5m"], "{:?}", store.asked());

        let patch = cache.only_patch();
        assert!(patch.last24.is_some(), "a 24-hour total");
        assert!(patch.last72.is_some());
        assert!(patch.season.is_some(), "§2a.7's re-derivation");
        // The columns `snow:depth` owns are untouched.
        assert_eq!(patch.depth, None);
        assert_eq!(patch.today, None);
        assert_eq!(patch.storm, None);
        assert_eq!(patch.fall_rate, None);
    }

    /// An incremental pass starts six hours behind the newest estimate, not at the season.
    #[tokio::test]
    async fn an_incremental_pass_re_derives_the_trailing_overlap() {
        let cache = Arc::new(Cache::default());
        // A gauge with estimates up to an hour ago.
        let newest = now() - chrono::Duration::hours(1);
        cache.seed(newest - chrono::Duration::hours(6), 73, 4.0);
        let five = buckets(
            now() - chrono::Duration::hours(7),
            chrono::Duration::minutes(5),
            &(0..84).map(|_| Some(100.0)).collect::<Vec<_>>(),
        );
        let mut body = smoothing_body(
            Series::default().with(BucketLevel::FiveMinute, five),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        let replacements = cache.replacements.lock().expect("not poisoned").clone();
        assert_eq!(replacements.len(), 1);
        assert_eq!(
            replacements[0].0,
            newest - chrono::Duration::hours(6),
            "six hours behind the newest estimate, which is the smoothing overlap"
        );
    }

    /// `snowlast24` is `max - min` over the estimates, and an empty window leaves the stored
    /// total alone rather than zeroing it.
    #[tokio::test]
    async fn the_totals_are_the_spread_of_the_estimates_and_absent_when_there_are_none() {
        let cache = Arc::new(Cache::default());
        let body = smoothing_body(Series::default(), Arc::clone(&cache));
        // Nothing stored: every total is absent.
        let patch = body
            .totals(&gauge("snowgauge"), now())
            .await
            .expect("a successful read");
        assert_eq!(patch.last24, None);
        assert_eq!(patch.last72, None);
        assert_eq!(patch.season, None);
        // Four inches at the season's start, rising to ten over the last day.
        let season = units::season_start(now(), denver()).expect("a real boundary");
        cache.seed(season, 10, 4.0);
        cache.seed(now() - chrono::Duration::hours(2), 10, 10.0);
        let patch = body
            .totals(&gauge("snowgauge"), now())
            .await
            .expect("a successful read");
        assert_eq!(patch.last24, Some(0.0), "the last day is flat at ten");
        assert_eq!(patch.last72, Some(0.0));
        assert_eq!(
            patch.season,
            Some(6.0),
            "ten at the peak, less four at the start"
        );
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

    /// The season total is `max - first` since 1 October in the **station's** zone, and it
    /// writes exactly one column.
    #[tokio::test]
    async fn the_season_total_writes_one_column() {
        let cache = Arc::new(Cache::default());
        let season = units::season_start(now(), denver()).expect("a real boundary");
        cache.seed(season, 5, 2.0);
        cache.seed(season + chrono::Duration::days(20), 5, 30.0);
        let mut body = Season {
            gauge: gauge("snowgauge"),
            cache: Arc::clone(&cache) as Arc<dyn SnowCache>,
            clock: Arc::new(TestClock::new(now())),
        };
        body.tick(&cx()).await.expect("a successful occurrence");
        let patch = cache.only_patch();
        assert_eq!(patch.season, Some(28.0), "thirty at the peak, less two");
        assert_eq!(patch.depth, None);
        assert_eq!(patch.last24, None);
        assert_eq!(patch.last72, None);
        assert_eq!(patch.today, None);
    }

    /// A gauge with no estimates writes nothing at all, which is the same "leave it alone"
    /// rule the depth refresh follows.
    #[tokio::test]
    async fn a_season_with_no_estimates_leaves_the_row_alone() {
        let cache = Arc::new(Cache::default());
        let mut body = Season {
            gauge: gauge("snowgauge"),
            cache: Arc::clone(&cache) as Arc<dyn SnowCache>,
            clock: Arc::new(TestClock::new(now())),
        };
        body.tick(&cx()).await.expect("a successful occurrence");
        assert!(cache.patches().is_empty());
    }

    /// A season that began with snow on the ground does not count that pack as having fallen
    /// during it — which is why the subtrahend is the **first** estimate and not the smallest.
    #[tokio::test]
    async fn the_season_subtracts_the_first_estimate_and_not_the_smallest() {
        let cache = Arc::new(Cache::default());
        let season = units::season_start(now(), denver()).expect("a real boundary");
        // Ten inches on the ground at the season's start, melting to one, then thirty.
        cache.seed(season, 2, 10.0);
        cache.seed(season + chrono::Duration::days(5), 2, 1.0);
        cache.seed(season + chrono::Duration::days(20), 2, 30.0);
        let total = season_total(
            &(Arc::clone(&cache) as Arc<dyn SnowCache>),
            &StationKey::new("snowgauge"),
            season,
            None,
        )
        .await
        .expect("a successful read");
        assert_eq!(total, Some(20.0), "thirty less the ten it started with");
    }

    /// **The owner's missed-storm correction** (2026-11-21): snowfall the gauge never
    /// measured, added to the season total.
    ///
    /// Ten inches measured plus a twelve-inch correction is twenty-two. The amount is
    /// stored in millimetres and the total is served in inches, so this also pins the one
    /// conversion.
    #[tokio::test]
    async fn an_operators_adjustment_is_added_to_the_measured_season_total() {
        let cache = Arc::new(Cache::default());
        let season = units::season_start(now(), denver()).expect("a real boundary");
        cache.seed(season, 2, 0.0);
        cache.seed(season + chrono::Duration::days(20), 2, 10.0);
        let adjustment = SeasonAdjustment {
            amount_mm: 12.0 * units::MM_PER_INCH,
            // Entered during the season it corrects, which is the ordinary case.
            set_at: season + chrono::Duration::days(30),
        };
        let total = season_total(
            &(Arc::clone(&cache) as Arc<dyn SnowCache>),
            &StationKey::new("snowgauge"),
            season,
            Some(adjustment),
        )
        .await
        .expect("a successful read");
        assert_eq!(total, Some(22.0), "ten measured plus twelve added");
    }

    /// **It stops at the season boundary**, which is the whole reason the amount carries an
    /// instant the operator never typed. A correction entered last season is not this
    /// season's snow, and a permanent constant would have gone on inflating every total
    /// after it until somebody remembered the setting existed.
    #[tokio::test]
    async fn an_adjustment_from_a_previous_season_is_not_counted() {
        let cache = Arc::new(Cache::default());
        let season = units::season_start(now(), denver()).expect("a real boundary");
        cache.seed(season, 2, 0.0);
        cache.seed(season + chrono::Duration::days(20), 2, 10.0);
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
        let total = season_total(
            &(Arc::clone(&cache) as Arc<dyn SnowCache>),
            &StationKey::new("snowgauge"),
            season,
            Some(stale),
        )
        .await
        .expect("a successful read");
        assert_eq!(total, Some(10.0), "the measured total, untouched");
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

    /// A gauge deployed late has **no measured series in this season at all** — which is
    /// exactly the case the correction exists for, so it must be the whole of the total
    /// rather than discarded beside a zero.
    #[tokio::test]
    async fn an_adjustment_is_the_total_when_nothing_has_been_measured_yet() {
        let cache = Arc::new(Cache::default());
        let season = units::season_start(now(), denver()).expect("a real boundary");
        // A series exists, and all of it predates this season.
        cache.seed(season - chrono::Duration::days(40), 2, 5.0);
        let adjustment = SeasonAdjustment {
            amount_mm: 12.0 * units::MM_PER_INCH,
            set_at: season + chrono::Duration::days(3),
        };
        let total = season_total(
            &(Arc::clone(&cache) as Arc<dyn SnowCache>),
            &StationKey::new("snowgauge"),
            season,
            Some(adjustment),
        )
        .await
        .expect("a successful read");
        assert_eq!(total, Some(12.0));

        // And with no series whatsoever — a gauge the smoother has never run for — the
        // adjustment is still an answer, because it does not depend on the sensor. That is
        // the one place this changes the meaning of `None`, and it is the deployed-late
        // case: the correction is entered before the gauge has produced anything.
        let empty = Arc::new(Cache::default());
        let total = season_total(
            &(empty as Arc<dyn SnowCache>),
            &StationKey::new("snowgauge"),
            season,
            Some(adjustment),
        )
        .await
        .expect("a successful read");
        assert_eq!(total, Some(12.0));
    }

    /// The tenth-of-an-inch serving floor applies **once, to the sum**. Two hundredths of
    /// an inch of correction on top of two hundredths measured is still nothing; a tenth
    /// either way is a tenth.
    #[tokio::test]
    async fn the_serving_threshold_applies_to_the_sum_and_not_to_each_half() {
        let cache = Arc::new(Cache::default());
        let season = units::season_start(now(), denver()).expect("a real boundary");
        // **The discriminating case**, which the first version of this test did not have:
        // two sub-threshold halves that sum ABOVE the threshold. At 0.02 + 0.02 both
        // orders of operation answer zero, so that fixture could not tell the
        // implementation from the bug it is named after.
        cache.seed(season, 2, 0.0);
        cache.seed(season + chrono::Duration::days(1), 2, 0.06);
        let tiny = SeasonAdjustment {
            amount_mm: 0.06 * units::MM_PER_INCH,
            set_at: season + chrono::Duration::days(2),
        };
        let total = season_total(
            &(Arc::clone(&cache) as Arc<dyn SnowCache>),
            &StationKey::new("snowgauge"),
            season,
            Some(tiny),
        )
        .await
        .expect("a successful read");
        // One sum, one threshold: 0.12 in rounds to 0.1. Thresholding each half first
        // would zero both and answer 0.0.
        assert_eq!(total, Some(0.1));

        // And genuinely-negligible halves are still nothing, which is the other half of
        // the property.
        let cache = Arc::new(Cache::default());
        cache.seed(season, 2, 0.0);
        cache.seed(season + chrono::Duration::days(1), 2, 0.02);
        let negligible = SeasonAdjustment {
            amount_mm: 0.02 * units::MM_PER_INCH,
            set_at: season + chrono::Duration::days(2),
        };
        let total = season_total(
            &(Arc::clone(&cache) as Arc<dyn SnowCache>),
            &StationKey::new("snowgauge"),
            season,
            Some(negligible),
        )
        .await
        .expect("a successful read");
        assert_eq!(total, Some(0.0), "0.04 in is under the threshold");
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
    /// level's 14-day retention still gets a season total, because the backfill reads the
    /// hour level for that part.
    ///
    /// Without the phases, a node commissioned in February reads `observations_5m` from
    /// 1 October, finds nothing before the retention horizon, writes no estimate for it, and
    /// `snowseason` reports the newest fortnight -- 3" instead of 60" -- until the next
    /// October, because the incremental path never looks back past the overlap again.
    #[tokio::test]
    async fn a_season_older_than_the_five_minute_retention_is_still_backfilled() {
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
        let mut body = smoothing_body(
            Series::default().with(BucketLevel::Hour, hourly),
            Arc::clone(&cache),
        );
        body.tick(&cx()).await.expect("a successful occurrence");
        let patch = cache.only_patch();
        let season_total = patch.season.expect("a season total");
        assert!(
            season_total > 3.0,
            "the whole season, not the retained fortnight: {season_total}"
        );
        assert!(
            !cache.estimates.lock().expect("not poisoned").is_empty(),
            "the hourly history reached the estimate series"
        );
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

    /// **`snowseason` must fall back to zero on 1 October.** Every estimate is suddenly
    /// older than the new season's boundary, and an unconditional "unknown" leaves last
    /// season's total on a frozen response for the whole of October.
    #[tokio::test]
    async fn the_first_day_of_a_season_reports_no_snow_rather_than_last_seasons() {
        let cache = Arc::new(Cache::default());
        let season = units::season_start(now(), denver()).expect("a real boundary");
        // A series that is entirely in the PREVIOUS season.
        cache.seed(season - chrono::Duration::days(30), 10, 48.0);
        let total = season_total(
            &(Arc::clone(&cache) as Arc<dyn SnowCache>),
            &StationKey::new("snowgauge"),
            season,
            None,
        )
        .await
        .expect("a successful read");
        assert_eq!(total, Some(0.0), "a new season has had no snow yet");
        // And the contrast: a gauge the smoother has never run for is still unknown.
        let fresh = Arc::new(Cache::default());
        let total = season_total(
            &(fresh as Arc<dyn SnowCache>),
            &StationKey::new("snowgauge"),
            season,
            None,
        )
        .await
        .expect("a successful read");
        assert_eq!(total, None);
    }
}
