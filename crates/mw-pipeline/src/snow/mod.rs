//! The three `snow:*` components — `docs/component-model.md` §4.3, W3 §2a.7, **W2a D-33**.
//!
//! ```text
//!        observations_1m / _5m / _1h / _1d
//!                         │
//!     ┌───────────────────┼────────────────────┐
//!     ▼                   ▼                    ▼
//!  snow:depth        snow:smoothing        snow:events
//!  Every { 30s }     Every { 15m }         Every { 15m }
//!     │                   │                    │
//!     │ snow_increments   │ snow_depth_        │ snow_events
//!     │ every total       │   estimates        │
//!     ▼
//!  snow_totals_cache  ──▶ /snow
//! ```
//!
//! # Three components, and one of them owns every total
//!
//! **D-33**: *"the snow cache becomes three, because they have independent periods,
//! failures and rate budgets"* — the Go controller's three tickers (a 30-second depth
//! refresh, a 15-minute event pass and a 15-minute smoothing pass).
//!
//! `snow:depth` writes every column of the totals row. Once per 5-minute bucket it erases
//! the gauge's dips ([`dips`]), walks what is left ([`threshold`]) and stores each counted
//! rise in `snow_increments`; the five snowfall totals are sums over that one list
//! ([`totals`]), so they cannot disagree with each other. The season total used to be a
//! fourth component, `snow:season:<station>`, and the 24- and 72-hour totals used to be
//! `snow:smoothing`'s, each with its own arithmetic over its own series.
//!
//! `mw_component::SnowPatch` is still a patch rather than a row: a tick that finds no
//! reading writes no depth, and leaves the stored one alone.
//!
//! # What these components are **not**
//!
//! - **Not `OnReading`.** Every one of the seven numbers is a function of a *window* of
//!   readings, which is **R2** (`docs/service-architecture.md` §2.5): maintained by a
//!   component, read from memory, never computed per request.
//! - **Not a wait-for-data loop.** The Go controller opens with
//!   `for !dataAvailable { select { case <-time.After(30 * time.Second): ... } }`, which is
//!   a component hand-rolling the scheduler. "Is this gauge producing data" is **data
//!   presence, not capability availability** (§2.2), so it is not a `Waiting` state either:
//!   the supervisor already ticks every 30 seconds, and a tick with nothing to compute
//!   writes no column and returns. The loop, its `hasRecentSnowData` query and its
//!   `stopChan` all disappear, and the component gains a `last run`, a `next run` and a
//!   `last error` it does not have today.
//! - **Not instrumented with a series of its own.** `crate::metrics` has none for these,
//!   deliberately: the supervisor's `mw_component_ticks_total{component,outcome}` is already
//!   the right grain, because one occurrence is one set of computations. `mw-output` needs
//!   two series because one upload occurrence can make three attempts; nothing here can.
//!
//! # No SQL, which is `ci/layers.toml`
//!
//! Every number here is computed in Rust from a bucket series read through
//! `mw_component::ReadingStore`, and written through `mw_component::SnowCache`. Go evaluates
//! the same arithmetic as four PL/pgSQL functions, two Go computers and a changepoint
//! detector, with the PL/pgSQL half reachable only through a live TimescaleDB — so none of
//! it had a unit test. `super::dips`, `super::threshold`, `super::totals`,
//! `super::smoothing`, `super::pelt` and `super::units` are the arithmetic, each tested
//! against a constructed series.

pub mod dips;
pub mod pelt;
pub mod smoothing;
pub mod threshold;
pub mod totals;
pub mod units;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use mw_component::{
    BoxFuture, BucketLevel, Builder, Capability, ComponentError, ComponentId, ComponentIdError,
    ComponentSpec, ConfigDigest, Cx, DepthEstimate, EventClass, FirstRun, MeanBucket,
    MeanSeriesQuery, Need, Phase, ReadingStore, SnowCache, SnowEvent, SnowIncrement, SnowPatch,
    Store, StoreError, Tick, Trigger, Zone,
};
use mw_types::{MetricKey, StationKey};
use tracing::{debug, info};

use crate::clock::{Clock, SystemClock};

/// `snow:depth`'s component id.
pub const DEPTH_ID: &str = "snow:depth";

/// `snow:smoothing`'s component id.
pub const SMOOTHING_ID: &str = "snow:smoothing";

/// `snow:events`' component id.
pub const EVENTS_ID: &str = "snow:events";

/// `snow:depth`'s period — §4.3's `Every { 30s }`.
pub const DEPTH_PERIOD: Duration = Duration::from_secs(30);

/// `snow:depth`'s per-tick deadline.
///
/// Up to eight round trips per gauge on a tick that derives: the minute read, the banded
/// depth and temperature reads, the increments and the upsert. Twenty seconds is inside the
/// period and two orders of magnitude more than those take, so a miss means the database is
/// not answering.
pub const DEPTH_DEADLINE: Duration = Duration::from_secs(20);

/// The period of the two 15-minute passes — §4.3 and W3 §2a.7 agree on this one.
pub const SLOW_PERIOD: Duration = Duration::from_secs(900);

/// Their per-tick deadline — W3 §2a.7's `deadline 60 s`.
pub const SLOW_DEADLINE: Duration = Duration::from_secs(60);

/// How far back `snow:depth` looks for a reading, for the depth and the rate.
///
/// One hour, which covers the rate's 30-minute lag with room for a late bucket. **It is not
/// a recency filter on the response**: `/snow` has none and must not acquire one (W1
/// Decision 16, fixture `snow-device-stale`), and what reproduces "an offline gauge returns
/// its last known depth indefinitely" is that the cache row **persists** — a tick that finds
/// no reading writes no depth column rather than writing a zero.
pub const DEPTH_LOOKBACK: Duration = Duration::from_secs(3600);

/// How recent the newer of the snowfall rate's two readings must be.
///
/// `bucket >= current_ts - interval '5 minutes'` in `calculate_current_snowfall_rate`.
pub const RATE_FRESH: Duration = Duration::from_secs(300);

/// How far back the older of the snowfall rate's two readings is.
///
/// `past_ts := current_ts - interval '30 minutes'`.
pub const RATE_LAG: Duration = Duration::from_secs(1800);

/// How far from that instant the older reading may be.
///
/// `bucket BETWEEN past_ts - interval '2 minutes' AND past_ts + interval '2 minutes'`.
pub const RATE_TOLERANCE: Duration = Duration::from_secs(120);

/// How far back of the last derivation the increments are re-derived.
///
/// Hindsight reaches back the dip filter's memory twice over (a valley, then the rise that
/// decides it): sixteen hours. A day is that with margin.
pub const REDERIVE: Duration = Duration::from_secs(24 * 3600);

/// How often the increments are re-derived: once per 5-minute bucket.
pub const DERIVE_EVERY: Duration = Duration::from_secs(300);

/// How far the smoothing pass re-derives behind its last estimate.
///
/// `startTime = lastEstTime.Time.Add(-6 * time.Hour)` — "overlap by 6 hours for smoothing
/// boundary". The quantile window is ±30 minutes, so six hours is an order of magnitude of
/// clearance, and the rate limiter's continuity across the seam is
/// `SnowCache::estimate_before`'s job rather than the overlap's.
pub const SMOOTHING_OVERLAP: Duration = Duration::from_secs(6 * 3600);

/// How many buckets one smoothing pass reads.
///
/// Under `mw_store::reader::MAX_ROWS` (10 000), which is the store's own cap on a bucket
/// read: a pass that asked for more would be silently truncated to the **oldest** 8 000 and
/// the newest buckets would never be estimated.
pub const PASS_BUCKETS: usize = 8_000;

/// How many passes one smoothing tick will make, per level.
///
/// The steady state is **one** — a 15-minute tick plus a six-hour overlap is about 80
/// buckets. The rest is the backfill, which [`BACKFILL`] bounds: at those levels a whole
/// season is 315 daily, 1 730 hourly and 3 744 five-minute buckets, so one pass per level
/// covers it and eight is slack rather than the operating point.
///
/// Go attempts the whole season in one pass, with its own `O(n²)` smoother, inside the same
/// 15-minute tick. Chunking it is what makes the work per tick bounded — and what makes
/// the deadline above a real bound rather than an aspiration.
pub const MAX_PASSES: usize = 8;

/// Which aggregate level the smoother and the increments read for history of a given age,
/// newest first.
///
/// **This is a retention constraint, not a resolution preference**, and getting it wrong is
/// the one way the season total can be silently too small.
/// `migrations/20261029234500_...sql` puts a retention policy on three of the four levels:
///
/// | Level | Retained | Read here for |
/// |---|---|---|
/// | `observations_5m` | 14 days | the newest 13 days |
/// | `observations_1h` | 90 days | 13 to 85 days old |
/// | `observations_1d` | **unbounded** | everything older |
///
/// A backfill that read the 5-minute level from the season's first instant — which is what
/// the obvious one-level loop does — would find **nothing** before the retention horizon,
/// write no estimate for it, and `snowseason` would then report only the newest fortnight:
/// 3″ instead of 60″ on a node commissioned in February, permanently, because the
/// incremental path never looks back further than [`SMOOTHING_OVERLAP`] again. Go does not
/// have this problem because its own `weather_5m` retention is six months.
///
/// Each horizon is inside its level's policy with margin, for the reason that migration
/// gives for sizing retention above the band it serves: a level is still being refreshed
/// for a while after its band closes.
///
/// **What mixing levels costs, stated.** An hourly or daily bucket is a *mean* distance over
/// its bucket, so a storm's peak inside one bucket is flattened — which makes the season
/// total conservative rather than wrong, and is what the Go SQL function chose deliberately
/// for the same number ("daily totals eliminate false positives from natural variance",
/// migration 016). The 24-hour and 72-hour totals are unaffected: their windows never reach
/// past the 5-minute band.
pub const BACKFILL: [(BucketLevel, Duration); 3] = [
    (BucketLevel::FiveMinute, Duration::from_secs(13 * 86_400)),
    (BucketLevel::Hour, Duration::from_secs(85 * 86_400)),
    // No horizon: `observations_1d` is "the only level read over all history", and is
    // deliberately unbounded.
    (BucketLevel::Day, Duration::MAX),
];

/// One chart range `snow:events` detects events for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventWindow {
    /// The `snow_events.hours` value — one of the four the column's `CHECK` permits.
    pub hours: u32,
    /// Which aggregate level the depth series is read from.
    pub level: BucketLevel,
    /// How many days back it is read, which is Go's `hours / 24 + 1`.
    pub days: i64,
    /// The median filter's kernel, in buckets.
    pub kernel: usize,
}

/// The four chart ranges, with the level and kernel each is detected at.
///
/// `hours` and `days` are Go's (`timeRanges := []int{24, 72, 168, 744}` and
/// `days = (hours / 24) + 1`). `kernel` is Go's `getSmoothingWindow` keyed on the level
/// rather than on a table name: 61 buckets at five minutes (five hours) and 5 at one hour
/// (also five hours).
///
/// # The level is a deviation for the three long windows, and it is measured
///
/// Go reads the 5-minute level for every window up to 168 hours. Both of the detector's
/// matrices are `O(n²)` in the bucket count (`super::pelt`), so that is 2 304 buckets for
/// the 168-hour window — a **42 MiB** kernel prefix sum and a **21 MiB** distance vector,
/// inside a 10-second budget, on a release target `ci/spike/probe` measured at ARM1176.
/// The faithful version does not complete there, and a detector that times out is a chart
/// with no bands on it.
///
/// What makes the hour level the right answer rather than a concession: the 5-minute series
/// is median-filtered with a **61-bucket** kernel before anything is detected, which is five
/// hours — so the signal being segmented is already hourly, and reading it hourly costs
/// resolution the filter has already removed. At these levels the largest window is 768
/// buckets: a 4.7 MiB prefix sum and a 2.4 MiB distance vector.
///
/// These events feed the website's accumulation bands. **No frozen response reads them**,
/// which is what makes the trade this item's to make.
pub const EVENT_WINDOWS: [EventWindow; 4] = [
    EventWindow {
        hours: 24,
        level: BucketLevel::FiveMinute,
        days: 2,
        kernel: 61,
    },
    EventWindow {
        hours: 72,
        level: BucketLevel::Hour,
        days: 4,
        kernel: 5,
    },
    EventWindow {
        hours: 168,
        level: BucketLevel::Hour,
        days: 8,
        kernel: 5,
    },
    EventWindow {
        hours: 744,
        level: BucketLevel::Hour,
        days: 32,
        kernel: 5,
    },
];

/// One snow gauge, as the `snow:*` components plan from it.
#[derive(Debug, Clone, PartialEq)]
pub struct SnowStation {
    /// Whose.
    pub key: StationKey,
    /// The station's resolved zone, for the local midnight and the season's boundary.
    ///
    /// `None` is a station with no usable `config.stations.timezone`, which [`register`]
    /// refuses by name.
    pub zone: Option<Zone>,
    /// Snowfall to add to this station's season total, and when the operator entered it.
    ///
    /// `config.stations.snow_season_adjustment_mm` and `..._set_at`: snow that fell before
    /// the gauge was measuring it, which no arithmetic over the measured series can
    /// recover. The instant is what scopes the amount to one season — its migration has
    /// why — and both are `None` in the ordinary case.
    pub season_adjustment: Option<SeasonAdjustment>,
    /// The thermometer this gauge's totals consult, if the operator named one.
    pub reference_temp: Option<ReferenceTemp>,
}

/// The thermometer a gauge's totals consult: another station and one of its readings.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceTemp {
    /// Whose thermometer.
    pub station: StationKey,
    /// Which of its readings.
    pub metric: MetricKey,
}

/// An operator's correction to one season's snowfall total.
///
/// The case is the owner's, stated 2026-11-21: the sensor is deployed late and misses the
/// first storm. That snow fell and the season total is the number a reader cares about, so
/// the correction is configuration rather than a fabricated reading in a column whose
/// value is that it holds what the sensor saw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeasonAdjustment {
    /// How much, in millimetres — the unit every snow quantity below the serving layer is.
    pub amount_mm: f64,
    /// When it was entered, which decides the season it counts toward.
    pub set_at: DateTime<Utc>,
}

impl SeasonAdjustment {
    /// The amount, if it belongs to the season that began at `season_start`.
    ///
    /// **Scoped to one season on purpose.** The owner declined per-adjustment dates, and a
    /// permanent constant has a worse failure mode than the inconvenience that avoids: the
    /// season rolls over on 1 October, so last year's missed storm would still be inflating
    /// this year's total, and every year's after, until somebody remembered the setting was
    /// there. An operator would open the page in October and see snow before any fell.
    ///
    /// Nothing asks the operator for a date — `set_at` is stamped from the clock on save —
    /// so from their side this is still one number in one box.
    #[must_use]
    pub fn within(&self, season_start: DateTime<Utc>) -> Option<f64> {
        (self.set_at >= season_start).then_some(self.amount_mm)
    }
}

/// What this crate needs from the configuration to plan the snow components.
pub trait SnowConfig {
    /// Whether this node has a weather database. Without one there is no `db:postgres`, so
    /// the hard needs below would have no provider and `plan()` would refuse the whole
    /// configuration (**D-44**).
    fn has_weather_database(&self) -> bool;

    /// Every enabled snow gauge, in station order.
    fn snow_stations(&self) -> Vec<SnowStation>;
}

/// Declare the three snow components.
///
/// # Every enabled gauge gets components, and a gauge with no zone is refused
///
/// **A gauge with no configured base distance used to be skipped here**, with a `warn`,
/// because every depth was `base - snowdistance` computed on this side and there was
/// nothing to compute without it. That is no longer true: the gauge holds its own
/// calibration and reports the depth, `crate::enrich` stores it, and these components read
/// the stored depth. So the configured base distance decides nothing here and the gauge is
/// planned either way.
///
/// That is also a better answer to the case the skip existed for. A gauge calibrated after
/// the daemon started used to need a configuration change to get its components; now the
/// depth simply starts arriving and the totals start filling, with nothing to restart.
///
/// - **No usable `timezone`** is a plan error naming the station, because every number
///   except the depth depends on a local boundary — "today" and "this season" are both
///   station-local (**D-24**) — and a silent fallback to UTC is the defect W3 §2.5's
///   consequence 2 records for the rainfall rollovers. `mw_pipeline::rollup::register` has
///   the full argument; the only difference is that this registrar refuses directly rather
///   than planning a zoneless `TzSource` for `plan()` to refuse, because none of the
///   components here is a `Calendar` and they would otherwise start without a zone.
pub fn register<C: SnowConfig + ?Sized>(
    cfg: &C,
    out: &mut Vec<ComponentSpec>,
) -> Result<(), SnowPlanError> {
    if !cfg.has_weather_database() {
        return Ok(());
    }
    let mut gauges = Vec::new();
    for station in cfg.snow_stations() {
        let Some(zone) = station.zone else {
            return Err(SnowPlanError::MissingTimeZone {
                station: station.key.to_string(),
            });
        };
        gauges.push(Gauge {
            key: station.key,
            zone,
            season_adjustment: station.season_adjustment,
            reference_temp: station.reference_temp,
        });
    }
    if gauges.is_empty() {
        // The ordinary case: most nodes have no snow gauge. `info` and not `warn` -- there
        // is nothing to fix.
        debug!("no snow gauge is configured, so no `snow:*` component is planned");
        return Ok(());
    }
    let shared = Arc::<[Gauge]>::from(gauges);
    out.push(depth_spec(Arc::clone(&shared))?);
    out.push(smoothing_spec(Arc::clone(&shared))?);
    out.push(events_spec(Arc::clone(&shared))?);
    info!(
        gauges = shared.len(),
        "planned the snow components: one depth refresh, one smoothing pass and one event pass"
    );
    Ok(())
}

/// Why a configuration does not produce a snow plan.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnowPlanError {
    /// A gauge with no usable `config.stations.timezone`.
    #[error(
        "snow gauge `{station}` has no usable IANA `timezone`, and every snow total except \
         the current depth is measured from a station-local boundary -- `snowtoday` from \
         local midnight and `snowseason` from 1 October. A fallback to UTC would make both \
         wrong by the station's offset, silently. Set `config.stations.timezone`."
    )]
    MissingTimeZone {
        /// Which station.
        station: String,
    },

    /// A component id that cannot be one.
    #[error("`{what}` cannot name a component")]
    BadId {
        /// What was being named.
        what: String,
        /// Why.
        #[source]
        source: ComponentIdError,
    },
}

/// One gauge, with everything resolved — the shape the bodies hold.
#[derive(Debug, Clone, PartialEq)]
struct Gauge {
    key: StationKey,
    zone: Zone,
    season_adjustment: Option<SeasonAdjustment>,
    reference_temp: Option<ReferenceTemp>,
}

/// What goes into a shared component's [`ConfigDigest`].
///
/// The gauges, their zones, their season adjustments and their reference thermometers: a
/// gauge added, moved to another zone, given a missed-storm correction or pointed at another
/// thermometer restarts the component, and a change elsewhere does not.
///
/// **The calibration is not in here any more.** It used to be — every depth was
/// `base - snowdistance` computed on this side — and the gauge holds its own calibration
/// now and reports the depth from it, so re-measuring a gauge changes nothing these
/// components compute and has nothing to restart.
fn digest_of(gauges: &[Gauge]) -> ConfigDigest {
    let mut s = String::new();
    for gauge in gauges {
        s.push_str(gauge.key.as_str());
        s.push('=');
        s.push_str(gauge.zone.name());
        // **In the digest**, because the season total is a function of it: an operator who
        // enters a missed storm and sees nothing change for fifteen minutes would enter it
        // again. A changed digest restarts the components that serve the number.
        if let Some(adjustment) = gauge.season_adjustment {
            s.push('+');
            s.push_str(&format!(
                "{:.3}@{}",
                adjustment.amount_mm,
                adjustment.set_at.timestamp()
            ));
        }
        if let Some(reference) = &gauge.reference_temp {
            s.push('~');
            s.push_str(reference.station.as_str());
            s.push('/');
            s.push_str(&format!("{:?}", reference.metric));
        }
        s.push(';');
    }
    ConfigDigest::of(&s)
}

/// A component id, with the refusal naming what could not be one.
fn component_id(name: &str) -> Result<ComponentId, SnowPlanError> {
    ComponentId::new(name).map_err(|source| SnowPlanError::BadId {
        what: name.to_string(),
        source,
    })
}

/// The needs every snow component declares.
///
/// `SnowCache` **H W** and `ReadingStore` **H** — §4.3's table, verbatim. The `ReadingStore`
/// handle is the read half of the one `db:postgres` publishes, upcast in the builder so that
/// after that line the body **cannot** store a reading even though both halves share the
/// capability.
fn needs() -> [Need; 2] {
    [
        Need::hard_write(Capability::SnowCache),
        Need::hard(Capability::ReadingStore),
    ]
}

/// Declare `snow:depth`.
fn depth_spec(gauges: Arc<[Gauge]>) -> Result<ComponentSpec, SnowPlanError> {
    let id = component_id(DEPTH_ID)?;
    let digest = digest_of(&gauges);
    Ok(ComponentSpec::new(
        id,
        Trigger::Every {
            period: DEPTH_PERIOD,
            deadline: DEPTH_DEADLINE,
            // **Not `Immediate`**, and the reason is that there is nothing cold to start:
            // `snow_totals_cache` persists, so `/snow` serves the last computed depth from
            // the first request after a restart. Thirty seconds of staleness on a column
            // with no recency filter is invisible.
            first: FirstRun::AtPhase,
            // `Spread`, not `Aligned`. `window:rollup` needs a fixed offset past the minute
            // boundary because it reads the bucket that materialises *on* it; this reads
            // whatever is there and writes no column when the newest bucket has not
            // arrived, so there is no boundary to be early for.
            phase: Phase::Spread,
            floor: Duration::ZERO,
        },
        Builder::tick(move |cx| {
            let gauges = Arc::clone(&gauges);
            async move {
                let cache = cx.hard::<Arc<dyn SnowCache>>()?;
                // The upcast to the half this component declared, which is what makes
                // `ReadingStore H` a fact of the type rather than of the declaration.
                let store: Arc<dyn ReadingStore> = cx.hard::<Arc<dyn Store>>()?;
                Ok(Depth {
                    gauges,
                    cache,
                    store,
                    clock: Arc::new(SystemClock),
                    attempted: Mutex::default(),
                })
            }
        }),
    )
    .requires(needs())
    // **W2a Decision 20's declaration for the snow half.** `/snow` depending on the gauge
    // having been read is *data presence*, not capability availability: modelling it as a
    // startup edge would mean the website does not serve until a gauge has reported, and
    // `/snow` has no recency filter precisely so that it keeps answering when one stops. So
    // it is declared here, rendered by `mw_api_mgmt::freshness` as "Snow totals last
    // calculated 3 minutes ago", and **never read by the scheduler**.
    //
    // Twice the period, which on a 30-second tick is a minute: unlike a forecast, these
    // numbers are cheap and a gauge that is reporting produces them every tick, so two
    // missed occurrences is already a component that is not keeping up.
    .freshness([mw_component::Freshness {
        capability: Capability::SnowCache,
        populated_by: component_id(DEPTH_ID)?,
        expected_max_age: DEPTH_PERIOD * 2,
    }])
    .config_digest(digest))
}

/// Declare `snow:smoothing`.
fn smoothing_spec(gauges: Arc<[Gauge]>) -> Result<ComponentSpec, SnowPlanError> {
    let id = component_id(SMOOTHING_ID)?;
    let digest = digest_of(&gauges);
    Ok(ComponentSpec::new(
        id,
        Trigger::Every {
            period: SLOW_PERIOD,
            deadline: SLOW_DEADLINE,
            first: FirstRun::AtPhase,
            phase: Phase::Spread,
            floor: Duration::ZERO,
        },
        Builder::tick(move |cx| {
            let gauges = Arc::clone(&gauges);
            async move {
                let cache = cx.hard::<Arc<dyn SnowCache>>()?;
                let store: Arc<dyn ReadingStore> = cx.hard::<Arc<dyn Store>>()?;
                Ok(Smoothing {
                    gauges,
                    cache,
                    store,
                    clock: Arc::new(SystemClock),
                })
            }
        }),
    )
    .requires(needs())
    .config_digest(digest))
}

/// Declare `snow:events`.
fn events_spec(gauges: Arc<[Gauge]>) -> Result<ComponentSpec, SnowPlanError> {
    let id = component_id(EVENTS_ID)?;
    let digest = digest_of(&gauges);
    Ok(ComponentSpec::new(
        id,
        Trigger::Every {
            period: SLOW_PERIOD,
            deadline: SLOW_DEADLINE,
            first: FirstRun::AtPhase,
            phase: Phase::Spread,
            floor: Duration::ZERO,
        },
        Builder::tick(move |cx| {
            let gauges = Arc::clone(&gauges);
            async move {
                let cache = cx.hard::<Arc<dyn SnowCache>>()?;
                let store: Arc<dyn ReadingStore> = cx.hard::<Arc<dyn Store>>()?;
                Ok(Events {
                    gauges,
                    cache,
                    store,
                    clock: Arc::new(SystemClock),
                })
            }
        }),
    )
    .requires(needs())
    .config_digest(digest))
}

// ---------------------------------------------------------------------------------------
// The bodies.

/// `snow:depth`'s body: the current depth, the rate, and the five snowfall totals.
struct Depth {
    gauges: Arc<[Gauge]>,
    cache: Arc<dyn SnowCache>,
    store: Arc<dyn ReadingStore>,
    clock: Arc<dyn Clock>,
    /// When each gauge's derivation last found nothing to derive. In memory only: the
    /// stored progress cannot say it, because a gauge with no readings must stay "never
    /// derived" so that its first reading starts a season-long pass.
    attempted: Mutex<HashMap<StationKey, DateTime<Utc>>>,
}

impl std::fmt::Debug for Depth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Depth")
            .field("gauges", &self.gauges.len())
            .finish_non_exhaustive()
    }
}

impl Tick for Depth {
    fn tick<'a>(&'a mut self, cx: &'a Cx) -> BoxFuture<'a, Result<(), ComponentError>> {
        Box::pin(async move {
            let now = self.clock.now();
            for gauge in self.gauges.iter() {
                // Several round trips per gauge, so cancellation is observed between gauges
                // (**D-24**): a stop during a tick over six should not wait for all of them.
                if cx.is_cancelled() {
                    return Err(ComponentError::Cancelled);
                }
                let patch = self.patch(gauge, now).await.map_err(|e| {
                    // The station is in the message, not only in a log field: a shared
                    // component with two gauges fails for one of them, and an operator
                    // reading `last_error` has no other way to learn which.
                    ComponentError::tick(format!("read snow gauge `{}`'s buckets", gauge.key), e)
                })?;
                write(&self.cache, gauge, patch).await?;
            }
            Ok(())
        })
    }
}

impl Depth {
    /// Every column of one gauge's totals row.
    async fn patch(&self, gauge: &Gauge, now: DateTime<Utc>) -> Result<SnowPatch, StoreError> {
        // One minute-level read serves both the depth and the rate: the rate's older
        // sample is thirty minutes back and the lookback is an hour.
        let minutes = self
            .store
            .mean_series(MeanSeriesQuery {
                station: gauge.key.clone(),
                metric: MetricKey::SnowDepth,
                level: BucketLevel::Minute,
                since: now - DEPTH_LOOKBACK,
                until: None,
                limit: buckets_in(DEPTH_LOOKBACK, BucketLevel::Minute),
            })
            .await?;

        let newest = minutes.iter().rev().find(|b| b.mean.is_some());
        // A tick that finds no reading writes **no depth column**, which is what makes the
        // row's persistence reproduce "an offline gauge returns its last known depth
        // indefinitely" (W1 Decision 16) without a recency filter anywhere.
        // The bucket **is** the depth: the gauge derives it from its own calibration and
        // `enrich` stores it, where this used to subtract a configured base distance from
        // the measured distance.
        let depth = newest.and_then(|bucket| bucket.mean.map(units::serving_inches));
        let fall_rate = rate(&minutes, now);

        self.derive(gauge, now).await?;
        let snowfall = self.snowfall(gauge, now).await?;
        Ok(SnowPatch {
            depth,
            fall_rate,
            source_through: newest.map(|b| b.bucket),
            ..snowfall
        })
    }

    /// Re-derive this gauge's recent increments, if a 5-minute bucket has passed.
    async fn derive(&self, gauge: &Gauge, now: DateTime<Utc>) -> Result<(), StoreError> {
        let through = self.cache.increments_through(&gauge.key).await?;
        let every =
            chrono::Duration::from_std(DERIVE_EVERY).unwrap_or(chrono::Duration::minutes(5));
        if through.is_some_and(|t| now - t < every) {
            return Ok(());
        }
        // The same pacing for a gauge with nothing to derive, which `through` never
        // records: without it every 30-second tick repeats the season-long read.
        if self.last_attempt(&gauge.key).is_some_and(|t| {
            let since = now - t;
            since >= chrono::Duration::zero() && since < every
        }) {
            return Ok(());
        }
        let rederive = chrono::Duration::from_std(REDERIVE).unwrap_or(chrono::Duration::hours(24));
        let start = match through {
            Some(t) => t.min(now) - rederive,
            // Never derived: the whole season, once.
            None => match units::season_start(now, gauge.zone) {
                Some(season) => season,
                // Unreachable: `register` refuses a gauge with no zone. Answered rather
                // than asserted, because a component body may not panic over a
                // configuration value.
                None => return Ok(()),
            },
        };
        let context = start - chrono::Duration::hours(dips::MEMORY_HOURS);
        let depths = banded(&self.store, &gauge.key, MetricKey::SnowDepth, context, now).await?;
        let temps: BTreeMap<DateTime<Utc>, f64> = match &gauge.reference_temp {
            Some(reference) => banded(
                &self.store,
                &reference.station,
                reference.metric,
                context,
                now,
            )
            .await?
            .into_iter()
            .filter_map(|b| b.mean.map(|t| (b.bucket, t)))
            .collect(),
            None => BTreeMap::new(),
        };
        let pairs: Vec<(DateTime<Utc>, Option<f64>)> =
            depths.iter().map(|b| (b.bucket, b.mean)).collect();
        let points: Vec<dips::Point> = threshold::depths_from(&pairs, None)
            .into_iter()
            .map(|(at, depth_mm)| dips::Point {
                at,
                depth_mm,
                temp_f: temps.get(&at).copied(),
            })
            .collect();
        let Some(first) = points.first() else {
            // Nothing the gauge reported in the window. Not recorded as derived, so a
            // gauge that has never reported is still "never derived" when it starts.
            if let Ok(mut attempted) = self.attempted.lock() {
                attempted.insert(gauge.key.clone(), now);
            }
            return Ok(());
        };
        // The walk's first sample is its baseline and can never be counted. When the
        // context before `start` is empty (the gauge was offline for longer than the
        // memory), that sample is at or after `start`, and replacing from `start` would
        // delete the increment counted there on an earlier pass -- 3.7" of the 2026-12-05
        // storm, on the history this was tested against.
        let from = match through {
            Some(_) => start.max(first.at + chrono::Duration::seconds(1)),
            None => start,
        };
        let series: Vec<(DateTime<Utc>, f64, bool)> = dips::fill(&points)
            .into_iter()
            .map(|f| (f.at, f.depth_mm, f.not_snow))
            .collect();
        let rows: Vec<SnowIncrement> = threshold::increments(&series)
            .into_iter()
            .filter(|&(at, _)| at >= from)
            .map(|(at, mm)| SnowIncrement {
                at,
                amount_mm: mm as f32,
            })
            .collect();
        self.cache
            .replace_increments(&gauge.key, from, now, &rows)
            .await
    }

    /// When this gauge's derivation last found nothing to derive, if it has.
    fn last_attempt(&self, station: &StationKey) -> Option<DateTime<Utc>> {
        self.attempted.lock().ok()?.get(station).copied()
    }

    /// The five snowfall totals, from the counted increments.
    ///
    /// `NOTHING` for a gauge whose increments have never been derived, which leaves the
    /// stored totals alone and writes no row for a gauge that has never reported. Once they
    /// have been, every total is known, and a window nothing fell in is a zero.
    async fn snowfall(&self, gauge: &Gauge, now: DateTime<Utc>) -> Result<SnowPatch, StoreError> {
        let (Some(midnight), Some(season)) = (
            units::local_midnight(now, gauge.zone),
            units::season_start(now, gauge.zone),
        ) else {
            return Ok(SnowPatch::NOTHING);
        };
        // The operator's correction for snow that fell before the gauge measured it, and
        // only if it belongs to this season ([`SeasonAdjustment::within`]).
        let added_in = gauge
            .season_adjustment
            .and_then(|a| a.within(season))
            .map(units::inches_from_mm);
        if self.cache.increments_through(&gauge.key).await?.is_none() {
            // Never derived, so nothing is known -- except the correction, which does not
            // depend on the sensor (the deployed-late case it exists for).
            return Ok(SnowPatch {
                season: added_in.map(units::serving_from_inches),
                ..SnowPatch::NOTHING
            });
        }
        let h72 = now - chrono::Duration::hours(72);
        let rows = self
            .cache
            .increments_since(&gauge.key, season.min(h72))
            .await?;
        let counted: Vec<(DateTime<Utc>, f64)> = rows
            .iter()
            .map(|r| (r.at, f64::from(r.amount_mm)))
            .collect();
        let season_mm = totals::since(&counted, season);
        let season_in = match added_in {
            // One sum, one serving threshold: thresholding each half would let a hundredth
            // of an inch of correction survive where a hundredth of an inch of snow does
            // not.
            Some(added) => units::serving_from_inches(units::inches_from_mm(season_mm) + added),
            // The same rounding as the other four, so the five cannot disagree by a tenth.
            None => units::serving_inches(season_mm),
        };
        Ok(SnowPatch {
            today: Some(units::serving_inches(totals::since(&counted, midnight))),
            last24: Some(units::serving_inches(totals::since(
                &counted,
                now - chrono::Duration::hours(24),
            ))),
            last72: Some(units::serving_inches(totals::since(&counted, h72))),
            storm: Some(units::serving_inches(totals::storm(&counted, now))),
            season: Some(season_in),
            ..SnowPatch::NOTHING
        })
    }
}

/// One metric's bucket means over `[from, now]`, each age read from the level that still
/// holds it ([`BACKFILL`]), oldest first.
///
/// Shared by the depth and the reference temperature, so their buckets line up.
async fn banded(
    store: &Arc<dyn ReadingStore>,
    station: &StationKey,
    metric: MetricKey,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Vec<MeanBucket>, StoreError> {
    let mut bands = Vec::new();
    let mut end = now;
    for (level, horizon) in BACKFILL {
        let start = horizon_start(now, horizon).map_or(from, |h| h.max(from));
        if start < end {
            bands.push((level, start, end));
        }
        end = start;
        if end <= from {
            break;
        }
    }
    let mut out = Vec::new();
    for (level, start, end) in bands.into_iter().rev() {
        out.extend(
            store
                .mean_series(MeanSeriesQuery {
                    station: station.clone(),
                    metric,
                    level,
                    since: start,
                    until: Some(end),
                    limit: PASS_BUCKETS,
                })
                .await?,
        );
    }
    Ok(out)
}

/// The current snowfall rate, inches per hour — `calculate_current_snowfall_rate`.
///
/// Two readings and a subtraction: the newest within [`RATE_FRESH`], and the one nearest
/// thirty minutes ago within [`RATE_TOLERANCE`] of it. `None` when either is missing, which
/// leaves the stored rate alone; Go returns `0.0` for the same case, and the difference is
/// deliberate — a gauge that has stopped reporting has an *unknown* rate, and writing zero
/// would claim it had stopped snowing.
///
/// Positive-only, which is Go's: `if snowfall_30min <= 0 then return 0`. A decreasing depth
/// is settling, not negative snowfall, and the rate is a rate **of snowfall**.
fn rate(minutes: &[MeanBucket], now: DateTime<Utc>) -> Option<f32> {
    let fresh_from = now - RATE_FRESH;
    let current = minutes
        .iter()
        .rev()
        .find(|b| b.mean.is_some() && b.bucket >= fresh_from)?;
    let target = now - RATE_LAG;
    let tolerance = chrono::Duration::from_std(RATE_TOLERANCE).ok()?;
    // Nearest to the target instant, which is Go's
    // `ORDER BY abs(extract(epoch from (bucket - past_ts))) LIMIT 1`.
    let past = minutes
        .iter()
        .filter(|b| b.mean.is_some() && (b.bucket - target).abs() <= tolerance)
        .min_by_key(|b| (b.bucket - target).abs())?;
    // **Depths**, so the newer sample less the older one. This read the distance series
    // until `/snow` moved onto the stored depth column, and the subtraction was the other
    // way round for it -- the snow got deeper as the sensor's distance to it shrank.
    //
    // It is the one consumer of this series that takes no base distance, so it was the one
    // the conversion did not reach by following that parameter: it is handed the same
    // `minutes` vector the depth and the liveness checks use. Getting it wrong inverted
    // `snowfallrate` on a frozen endpoint -- fresh snow reported as zero, a settling pack
    // reported as snowfall -- and the two fixtures below are seeded as depths so that they
    // assert what their names say.
    let fell_mm = current.mean? - past.mean?;
    if fell_mm <= 0.0 {
        return Some(0.0);
    }
    // Half an hour extrapolated to an hour, which is Go's `hourly_rate := snowfall_30min * 2`.
    Some(units::serving_inches(fell_mm * 2.0))
}

/// How many buckets a window holds at one level, as a read's `limit`.
///
/// One more than the window needs, because the window's own first and last buckets are both
/// partly inside it.
fn buckets_in(window: Duration, level: BucketLevel) -> usize {
    (window.as_secs() / level.span().as_secs()) as usize + 1
}

/// Write a patch, unless it carries nothing.
///
/// **A patch with no column does not touch the row**, and that is the one behaviour worth
/// stating: `/snow` distinguishes "no row at all" from "a row of zeros" (fixture
/// `snow-device-never-reported` against `snow-device-stale`), so a tick that found nothing
/// to compute must not insert a row of zeros for a gauge that has never reported. It would
/// render identically today and it would destroy an operational distinction
/// `mw_component::SnowCache::totals` goes out of its way to keep.
async fn write(
    cache: &Arc<dyn SnowCache>,
    gauge: &Gauge,
    patch: SnowPatch,
) -> Result<(), ComponentError> {
    if patch.is_empty() {
        debug!(
            station = %gauge.key,
            "nothing to compute for this gauge on this tick, so its cache row is untouched"
        );
        return Ok(());
    }
    cache.store_totals(&gauge.key, patch).await.map_err(|e| {
        ComponentError::tick(
            format!("write snow gauge `{}`'s totals cache", gauge.key),
            e,
        )
    })
}

/// `snow:smoothing`'s body: the estimated depth series. It writes no total.
struct Smoothing {
    gauges: Arc<[Gauge]>,
    cache: Arc<dyn SnowCache>,
    store: Arc<dyn ReadingStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Smoothing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Smoothing")
            .field("gauges", &self.gauges.len())
            .finish_non_exhaustive()
    }
}

impl Tick for Smoothing {
    fn tick<'a>(&'a mut self, cx: &'a Cx) -> BoxFuture<'a, Result<(), ComponentError>> {
        Box::pin(async move {
            let now = self.clock.now();
            for gauge in self.gauges.iter() {
                // Cancellation observed between gauges (**D-24**): the backfill can be
                // several passes long and a stop should not have to wait for all of them.
                if cx.is_cancelled() {
                    return Err(ComponentError::Cancelled);
                }
                let estimated = self.estimate(gauge, now, cx).await.map_err(|e| {
                    ComponentError::tick(
                        format!("estimate snow gauge `{}`'s depth series", gauge.key),
                        e,
                    )
                })?;
                if estimated > 0 {
                    debug!(
                        station = %gauge.key,
                        estimates = estimated,
                        "re-derived the smoothed depth series"
                    );
                }
            }
            Ok(())
        })
    }
}

impl Smoothing {
    /// Re-derive the estimate series, in bounded passes. Returns how many rows were written.
    ///
    /// One phase per level in [`BACKFILL`], oldest history first, each phase chunked into at
    /// most [`MAX_PASSES`] passes of [`PASS_BUCKETS`]. In the steady state only the last
    /// phase has anything to do and it is one pass of about eighty buckets; the earlier
    /// phases exist for the cold start, where reading the 5-minute level over a whole season
    /// would read a level the schema deletes after fourteen days.
    async fn estimate(
        &self,
        gauge: &Gauge,
        now: DateTime<Utc>,
        cx: &Cx,
    ) -> Result<usize, StoreError> {
        // Where this tick starts: six hours behind the newest estimate, or the season's
        // first instant for a station that has none.
        let start = match self.cache.newest_estimate(&gauge.key).await? {
            Some(newest) => newest.bucket - overlap(),
            None => match units::season_start(now, gauge.zone) {
                Some(season) => {
                    info!(
                        station = %gauge.key,
                        from = %season,
                        "no smoothed depth estimates for this gauge, so backfilling from \
                         the season's first instant"
                    );
                    season
                }
                // Unreachable for the same reason `Depth::derive`'s is.
                None => return Ok(0),
            },
        };
        let mut written = 0;
        // Each phase's window ends where the next finer level's begins, so the phases
        // partition `[start, now]` with no gap and no double coverage beyond the overlap.
        // Walked coarsest first, so the rate limiter's carried state always exists by the
        // time a finer phase needs it.
        let mut phases: Vec<(BucketLevel, DateTime<Utc>, DateTime<Utc>)> = Vec::new();
        let mut phase_end = now;
        for (level, horizon) in BACKFILL {
            let phase_start = match horizon_start(now, horizon) {
                // A bounded level: this phase covers its own band, and anything older
                // belongs to the next, coarser one.
                Some(boundary) => boundary.max(start),
                // The unbounded level takes whatever is left.
                None => start,
            };
            if phase_start < phase_end {
                phases.push((level, phase_start, phase_end));
            }
            phase_end = phase_start;
            if phase_end <= start {
                break;
            }
        }
        phases.reverse();
        for (level, phase_start, phase_end) in phases {
            let pass = Duration::from_secs(level.span().as_secs() * PASS_BUCKETS as u64);
            let mut from = phase_start;
            for _ in 0..MAX_PASSES {
                // Observed inside the loop and not only between gauges: a cold-start
                // backfill is three phases of up to eight passes, and a stop should not
                // have to wait for all of them (**D-24**).
                if cx.is_cancelled() {
                    return Ok(written);
                }
                let until = (from + pass).min(phase_end);
                let series = self
                    .store
                    .mean_series(MeanSeriesQuery {
                        station: gauge.key.clone(),
                        metric: MetricKey::SnowDepth,
                        level,
                        since: from,
                        until: Some(until),
                        limit: PASS_BUCKETS,
                    })
                    .await?;
                // The rate limiter's carried state: the newest estimate from **before** this
                // pass's window. Re-read per pass, because the previous pass wrote one.
                let previous = self.cache.estimate_before(&gauge.key, from).await?;
                let rows = estimates(&series, previous);
                // **The replace is bounded above as well as below**, which the one-level
                // version did not need: a coarse phase must not delete the finer estimates
                // that follow it, and `until` is where the next phase begins.
                self.cache
                    .replace_estimates(&gauge.key, from, Some(until), &rows)
                    .await?;
                written += rows.len();
                if until >= phase_end {
                    break;
                }
                // The next pass starts inside this one, by the smoothing overlap: its first
                // samples are then limited against an estimate that is outside its own
                // window.
                from = until - overlap();
            }
        }
        Ok(written)
    }
}

/// The instant a retention horizon begins, or `None` for an unbounded level.
fn horizon_start(now: DateTime<Utc>, horizon: Duration) -> Option<DateTime<Utc>> {
    let horizon = chrono::Duration::from_std(horizon).ok()?;
    now.checked_sub_signed(horizon)
}

/// The smoothing overlap as a `chrono` duration.
fn overlap() -> chrono::Duration {
    chrono::Duration::from_std(SMOOTHING_OVERLAP).unwrap_or_else(|_| chrono::Duration::hours(6))
}

/// One pass's estimates: the stored depth series, converted, smoothed and rate-limited.
fn estimates(series: &[MeanBucket], previous: Option<DepthEstimate>) -> Vec<DepthEstimate> {
    let pairs: Vec<(DateTime<Utc>, Option<f64>)> =
        series.iter().map(|b| (b.bucket, b.mean)).collect();
    // The carried estimate is the depth before this pass, so a dropout in the pass's first
    // bucket reads against it rather than as bare ground.
    let prior = previous.map(|p| f64::from(p.depth_in) * units::MM_PER_INCH);
    let samples: Vec<smoothing::Sample> = threshold::depths_from(&pairs, prior)
        .into_iter()
        .map(|(at, depth_mm)| smoothing::Sample {
            at,
            depth_in: depth_mm / units::MM_PER_INCH,
        })
        .collect();
    if samples.is_empty() {
        return Vec::new();
    }
    let carried = previous.map(|prior| smoothing::Sample {
        at: prior.bucket,
        depth_in: f64::from(prior.depth_in),
    });
    let limited = smoothing::estimate(&samples, carried);
    samples
        .iter()
        .zip(limited)
        .map(|(sample, depth_in)| DepthEstimate {
            bucket: sample.at,
            depth_in: depth_in as f32,
        })
        .collect()
}

/// `snow:events`' body: the classified accumulation segments per chart range.
struct Events {
    gauges: Arc<[Gauge]>,
    cache: Arc<dyn SnowCache>,
    store: Arc<dyn ReadingStore>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Events {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Events")
            .field("gauges", &self.gauges.len())
            .finish_non_exhaustive()
    }
}

impl Tick for Events {
    fn tick<'a>(&'a mut self, cx: &'a Cx) -> BoxFuture<'a, Result<(), ComponentError>> {
        Box::pin(async move {
            let now = self.clock.now();
            for gauge in self.gauges.iter() {
                for window in EVENT_WINDOWS {
                    // Four windows per gauge, each an `O(n²)` detection: cancellation is
                    // observed between them so a stop does not wait for the longest.
                    if cx.is_cancelled() {
                        return Err(ComponentError::Cancelled);
                    }
                    let detected = self.detect(gauge, window, now).await.map_err(|e| {
                        ComponentError::tick(
                            format!(
                                "detect snow gauge `{}`'s events over {} hours",
                                gauge.key, window.hours
                            ),
                            e,
                        )
                    })?;
                    self.cache
                        .replace_events(&gauge.key, window.hours, &detected)
                        .await
                        .map_err(|e| {
                            ComponentError::tick(
                                format!("write snow gauge `{}`'s events", gauge.key),
                                e,
                            )
                        })?;
                    debug!(
                        station = %gauge.key,
                        hours = window.hours,
                        events = detected.len(),
                        "detected the snow accumulation events for this chart range"
                    );
                }
            }
            Ok(())
        })
    }
}

impl Events {
    /// One `(gauge, window)`'s contributing segments.
    async fn detect(
        &self,
        gauge: &Gauge,
        window: EventWindow,
        now: DateTime<Utc>,
    ) -> Result<Vec<SnowEvent>, StoreError> {
        let series = self
            .store
            .mean_series(MeanSeriesQuery {
                station: gauge.key.clone(),
                metric: MetricKey::SnowDepth,
                level: window.level,
                since: now - chrono::Duration::days(window.days),
                until: None,
                limit: pelt::MAX_POINTS,
            })
            .await?;
        let pairs: Vec<(DateTime<Utc>, Option<f64>)> =
            series.iter().map(|b| (b.bucket, b.mean)).collect();
        let depths = threshold::depths_from(&pairs, None);
        if depths.is_empty() {
            // No usable readings in the window, so no events -- and the empty write above
            // is what removes the ones the last pass found. A chart that kept drawing a
            // week-old band would be worse than one with no band.
            return Ok(Vec::new());
        }
        // Truncated to the newest buckets **here**, before the detector, because this is
        // where the instants live: `pelt::segments` enforces the same cap on its own input
        // (it is where the `O(n²)` matrices are allocated), and the segment indices it
        // returns are indices into whatever it was given -- so the instant list has to have
        // been cut the same way or a band would be labelled with another day's times.
        // `EVENT_WINDOWS` keeps every window under 800 buckets, so this is a no-op today.
        let depths = &depths[depths.len().saturating_sub(pelt::MAX_POINTS)..];
        let values: Vec<f64> = depths.iter().map(|&(_, mm)| mm).collect();
        let (_smoothed, segments) = pelt::segments(&values, window.kernel);
        Ok(segments
            .into_iter()
            // Go's `if seg.SnowMM > 0`, written as the class as well: the table's own
            // `CHECK` ties a non-null accumulation to exactly these two classes, so the
            // filter and the constraint cannot disagree.
            .filter(|segment| segment.class.contributes() && segment.snow_mm > 0.0)
            .map(|segment| SnowEvent {
                // The segment's own first and last bucket, which `classify` indexes into
                // the depth series and this maps back to instants.
                start: depths[segment.start].0,
                end: depths[segment.end - 1].0,
                class: segment.class,
                start_depth_mm: segment.start_depth_mm as f32,
                end_depth_mm: segment.end_depth_mm as f32,
                accumulation_mm: Some(segment.snow_mm as f32),
            })
            .collect())
    }
}

/// Every class a segment can be, for the exhaustiveness the table's `CHECK` mirrors.
///
/// Here rather than in `mw-component` because this is the crate that classifies: the handle
/// trait needs the enum and not the roster.
pub const EVENT_CLASSES: [EventClass; 4] = [
    EventClass::Accumulation,
    EventClass::Plateau,
    EventClass::Redistribution,
    EventClass::SpikeThenSettle,
];

#[cfg(test)]
mod tests;
