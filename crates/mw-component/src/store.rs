//! The reading store's **write** half: the handle `writer:timescale` resolves.
//!
//! # Why this is a separate trait from the read side, and why it shares its capability
//!
//! W3 §2a.1 names three shapes over **one** `sqlx::PgPool` — `TimescaleSink` (write),
//! `ReadingStore` (read) and the fan-out tap (live) — and says they are "named separately
//! so nobody makes the website a sink" (**D-30**). The separation that does the work is
//! the one in the types: `api:legacy` is handed `LatestSnapshot` and never a store handle,
//! so it *cannot* query (**D-35**), and nothing that serves bytes can reach [`ReadingSink`]
//! because nothing that serves bytes declares `Capability::ReadingStore`.
//!
//! It shares `Capability::ReadingStore` with the read half for the same reason
//! [`crate::Ingress`] shares `Capability::ReadingStream` with [`crate::ReadingStream`]: it
//! is the same resource seen from the other end, and `Access::Read` versus `Access::Write`
//! is what distinguishes the two consumers. W2a §4.1b writes `writer:timescale`'s
//! requirement as `ReadingStore` **H W** — hard, write — which is that distinction
//! declared rather than inferred.
//!
//! **Settled here, by the item that needed it (M3-4).** `db:postgres` publishes exactly
//! one handle per capability, and until this item that handle was `Arc<dyn ReadingSink>` —
//! the write half alone. The read half (`window`, and the `span`/`latest`/`almanac` that
//! arrive with M4-1 and M4-2 — W3 §2a.1) needed somewhere to live, and the design left two
//! shapes:
//!
//! 1. one published handle offering both halves, each still its own trait, which keeps
//!    `Capability::ReadingStore` as "the pool is usable"; or
//! 2. the write half travelling outside the capability bus, which is what `Ingress` does
//!    today — `main` hands it to the configuration rather than publishing it (`mw_station`'s
//!    `config` module records why).
//!
//! **Shape 1 is taken**, and shape 2 is not available here for a reason worth stating
//! rather than rediscovering: the `Ingress` precedent works because `main` *constructs* the
//! spool, so it has something to hand over before `plan()` runs. The pool does not exist
//! until `db:postgres`'s own task has connected and asserted **D-62** against it, so there
//! is nothing for a registrar to hand anybody. Making shape 2 work would mean moving the
//! pool into `main` as a fourth root resource, which is the `ValidateTimescaleDBConfig`-in-
//! a-constructor shape **D-27** rejects and which W2a §4.1 split `db:postgres` from
//! `writer:timescale` precisely to avoid.
//!
//! So [`Store`] is the published type: a trait with **no methods of its own**, whose only
//! content is that it is both halves. That is the part **D-30** is about — "named
//! separately so nobody makes the website a sink" — and it survives intact, because
//! [`ReadingSink`] and [`ReadingStore`] are still two traits with two query sets and
//! `mw-api-legacy` is handed neither. What a consumer does with the handle is upcast it to
//! the half it declared: `writer:timescale` keeps an `Arc<dyn ReadingSink>` and
//! `window:rollup` keeps an `Arc<dyn ReadingStore>`, so neither can reach the other's
//! methods after `build` even though both resolved the same capability.
//!
//! Recorded as **A-M3-4-1** in `docs/reconciliation.md`'s *Proposed amendments* section,
//! because it resolves a choice the design deliberately left open rather than contradicting
//! a decision.
//!
//! **The third shape — two handle *types* published under one capability — is not
//! representable, and it is the one somebody will reach for.** `Capability::ReadingStore`
//! is `Arity::Exclusive`; `Publisher::publish` replaces per `(provider, capability)` and
//! `CapabilitySlot::sole` returns the single entry, so a `db:postgres` that published both
//! `Arc<dyn ReadingSink>` and `Arc<dyn ReadingStore>` would have the second clobber the
//! first, and the first consumer's `cx.hard()` would then fail with
//! `BuildError::HandleTypeMismatch` — at build time, not compile time. That is why neither
//! half implements [`crate::CapabilityHandle`] on its own: the only type the bus will
//! accept for this capability is `Arc<dyn Store>`, so the mistake does not compile.

use std::sync::Arc;

use mw_types::{Envelope, Reading};

use crate::body::BoxFuture;
use crate::capability::Capability;
use crate::cx::CapabilityHandle;

/// What one `store` call did.
///
/// `stored` is the length of the **prefix** that is durably in the database, not a count
/// of successes: a `Sink` must be able to say "the first 100 of these 256 are in", and a
/// count with holes in it is not a position a cursor can take (`mw_pipeline::Acked`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stored {
    /// How many envelopes, from the start of the batch, are durable.
    pub stored: usize,
    /// How many rows the statement actually wrote.
    ///
    /// Lower than `stored` when two envelopes in one batch carry the same
    /// `(station_id, time)`: the unique index means the second would overwrite the first,
    /// so they are collapsed before the statement runs. Counted rather than silent,
    /// because a station whose every reading collapses is a station whose observations are
    /// one row per batch and nothing else would say so.
    pub rows: u64,
}

/// The write half of the reading store (W3 §2a.1's `TimescaleSink`).
///
/// One method, because a handle trait is the query set its consumer writes and
/// `writer:timescale` writes exactly one query. **D-56**'s projections are part of it
/// rather than a second method: `stations.last_seen` and `station_metrics` are maintained
/// by the same component, in the same transaction as the rows they describe, so a caller
/// cannot store readings and forget them.
pub trait ReadingSink: Send + Sync + 'static {
    /// Store a batch in order, returning how much of it is durable.
    ///
    /// **Idempotent over a replayed prefix**, which for `writer:timescale` is
    /// `ON CONFLICT (station_id, time) DO UPDATE` — the property W3 §2.3 requires of every
    /// durable sink, because a cancelled delivery replays whatever prefix it had already
    /// written.
    ///
    /// **An unreported metric is `NULL`, never `0.0`** (**D-26**). The frozen contract's
    /// zeros are produced one layer later, at the DTO (§1.7).
    fn store<'a>(&'a self, batch: &'a [Envelope]) -> BoxFuture<'a, Result<Stored, StoreError>>;
}

/// The read half of the reading store (W3 §2a.1's `ReadingStore`).
///
/// **Named separately from [`ReadingSink`] and kept that way** (**D-30**): delivery policy,
/// batching and idempotence on one side; bucket selection and the roll-up's inputs on the
/// other. Nothing that serves bytes declares `Capability::ReadingStore`, so nothing that
/// serves bytes can reach either half — which is the structural form of "the website is not
/// a sink", and of W2a Decision 35's `/latest` handler that *cannot* query.
///
/// # The query set is three methods, and each has exactly one caller
///
/// A handle trait is the query set its consumer writes (this crate's module doc), and the
/// consumer here is `window:rollup`. The three are not three ways of saying the same thing:
///
/// | Method | Answers | Why it cannot be one of the others |
/// |---|---|---|
/// | [`ReadingStore::buckets`] | the recent 1-minute buckets, whole | the ring resolves *any* declared `(metric, agg)`, so it needs every column — but only ever an hour of them |
/// | [`ReadingStore::totals`] | one sum per `(level, range)` | a year of 1-minute buckets is 525,600 rows; summed server-side at the level that tiles the range it is ~530 |
/// | [`ReadingStore::series`] | one `total` per bucket, in order | a **gap** is not expressible as a sum, and the storm's start is the far side of a dry gap |
/// | [`ReadingStore::latest`] | the newest **raw** reading, whole | the three above read aggregate state, and a snapshot is rendered from a reading |
///
/// `latest` is M4-1's addition and has exactly one caller: `snapshot:warm`, the
/// `OnStartup` component that seeds the snapshot table so a restart does not 404 a station
/// that was inside the 10-minute window (**D-37**). **It is not on a request path** —
/// `api:legacy` is handed `LatestSnapshot` and never this trait, which is what makes
/// `/latest`'s zero queries structural (**D-35**) — and W3 §2a.1 says so in the signature's
/// own comment.
///
/// `span` and `almanac` (W3 §2a.1) are still absent because nothing calls them yet: both
/// are M4-2's. They are additions to this trait when that item lands, which is the same
/// rule [`crate::StationRegistry`] grew under — a method with no caller is a signature
/// nobody has checked against a query.
pub trait ReadingStore: Send + Sync + 'static {
    /// Every 1-minute aggregate bucket for one station at or after `since`, oldest first.
    ///
    /// The whole bucket: one value per column the 1-minute level declares, in
    /// `mw_types::LEVELS[0].columns` order, so a consumer indexes rather than names. That
    /// is 624 columns today, which sounds like a lot and is the only answer that works —
    /// `window:rollup` publishes a capability whose declarations it does not know until
    /// `aprs:*` and `wu:*` arrive (M6-2), so a narrower query would be a guess at somebody
    /// else's table. It stays cheap because the refresh is **incremental**: a tick asks for
    /// the buckets after the newest one it holds, which in the steady state is one.
    fn buckets<'a>(&'a self, q: BucketQuery) -> BoxFuture<'a, Result<Vec<Bucket>, StoreError>>;

    /// One sum of a `total`-strategy metric per requested piece, in the order asked.
    ///
    /// Each [`Piece`] names the aggregate **level** it is read from, because the caller is
    /// the only thing that knows a range's boundaries are bucket-aligned at that level —
    /// which is what makes stitching levels exact rather than approximate. **D-13**'s
    /// composable state is what licenses it: a 1-hour bucket's `total` is the sum of its
    /// sixty 1-minute buckets' totals, in double precision (**D-14**), so replacing them
    /// with it changes no value.
    ///
    /// `None` for a piece no bucket fell in, which the caller combines rather than
    /// defaulting: the sum of "nothing recorded" and "0.3 inches" is 0.3 inches, and the
    /// sum of nothing at all is **not** zero (**D-26**). `COALESCE(SUM(...), 0)` is exactly
    /// what `rainfall_calc.go` writes and exactly what makes an offline gauge report a dry
    /// day.
    fn totals<'a>(&'a self, q: TotalsQuery) -> BoxFuture<'a, Result<Vec<Option<f64>>, StoreError>>;

    /// A `total`-strategy metric's value per bucket at one level, oldest first.
    ///
    /// The one query whose *shape* is the answer rather than its sum. `window:rollup` finds
    /// the current rain event's start by looking for the most recent dry gap, and a gap
    /// cannot be expressed as a total — which is why the Go implementation's
    /// `calculate_storm_rainfall` gives up and defines the storm as "any rainfall in the
    /// last 24 hours" with a comment saying `-- Simple approach`.
    fn series<'a>(&'a self, q: SeriesQuery) -> BoxFuture<'a, Result<Vec<Bucketed>, StoreError>>;

    /// A `mean`-strategy metric's **finalised mean** per bucket at one level, oldest first.
    ///
    /// [`ReadingStore::series`]' counterpart for the other strategy, and a separate method
    /// rather than a flag on that one because the arithmetic differs: a `total` metric is
    /// one column and a `mean` metric is a `_sum`/`_count` pair that has to be divided
    /// (**D-11** — the aggregate levels hold composable *state*, not values). A caller that
    /// had to know that would be a caller reimplementing `mw_circular_mean()`'s mistake in
    /// a different place.
    ///
    /// Added by the `snow:*` components (M6-3), which are the first consumer of a shaped
    /// read of a non-`total` metric: every one of the seven numbers `/snow` serves is a
    /// function of the *shape* of `snowdistance` over a window — a dual-threshold walk, a
    /// quantile smoother, a changepoint detector — and none of them is expressible as a
    /// sum. `window:rollup` never needed it because the nine values it maintains are gusts,
    /// rates and calendar totals, which are maxima and sums.
    ///
    /// `None` for a bucket whose `_count` is zero or NULL, which the caller skips rather
    /// than interpolates: a gauge that was unplugged for an hour did not measure a depth of
    /// zero, and [`ReadingStore::totals`]' note has the general form of that argument.
    ///
    /// `Err` for a metric that declares no `mean` strategy at `level`, which is a property
    /// of the *request* and therefore `Fatal` — the next call asks the same thing.
    fn mean_series<'a>(
        &'a self,
        q: MeanSeriesQuery,
    ) -> BoxFuture<'a, Result<Vec<MeanBucket>, StoreError>>;

    /// The newest **raw** reading for one station at or after `since`, whole.
    ///
    /// `since` rather than "the newest, ever", because the one caller's question is W1's
    /// recency rule: `snapshot:warm` wants the reading that would make `/latest` answer
    /// 200, which is one inside the last ten minutes. Pushing the bound into the statement
    /// is also what keeps it an index seek on a hypertable rather than a scan that finds a
    /// row from last March and has it discarded.
    ///
    /// `None` is a station with nothing in the window — a station that is offline, or one
    /// that has never reported. Not an error, for [`ReadingStore::totals`]'s reason: the
    /// absence of a reading is a fact about the station and not a failure of the query.
    ///
    /// **Raw, not aggregated.** A snapshot is rendered from a reading, and the 1-minute
    /// level holds `_sum`/`_count` pairs rather than values (**D-11**), so finalising one
    /// into a reading would mean serving a station's last minute as a mean of itself.
    fn latest<'a>(&'a self, q: LatestQuery) -> BoxFuture<'a, Result<Option<Reading>, StoreError>>;

    /// `/span`'s range: the materialised buckets plus the trailing partial one.
    ///
    /// **One method returning both halves is D-55.** The tail is aggregated from raw
    /// because every level is `materialized_only` — three of the four are the source of
    /// another, so none may serve a bucket the next one up has not seen — and a caller that
    /// had to remember to ask for it separately would eventually not. [`SpanQuery`] has how
    /// the 60-second prefix cache of **D-54** is expressed without a second method.
    ///
    /// `Err` for a column the level does not declare, which is a property of the
    /// *request*: a `(metric, agg)` the registry gives no column for is a declaration to
    /// fix, and `Fatal` because the next call asks the same thing.
    fn span<'a>(&'a self, q: SpanQuery) -> BoxFuture<'a, Result<Span, StoreError>>;

    /// Buckets at any level over `[from, until)` as mergeable state, plus the buckets the
    /// aggregate has not materialised yet and the still-filling one, from raw, when the range
    /// reaches them. `span`'s counterpart for a range that may be in the past and for a caller
    /// that merges buckets into wider steps. `Err` for a column the level does not declare.
    fn range<'a>(&'a self, q: RangeQuery) -> BoxFuture<'a, Result<Range, StoreError>>;

    /// One station's cached extremes, for `/almanac`.
    ///
    /// Every row the table holds, in no promised order: the frozen response's key order is
    /// the DTO's field order and the handler places each row by name, so an order here
    /// would be a second place that decided it.
    ///
    /// An empty `Vec` is a station with no cached extremes, which `/almanac` renders as
    /// `{}` — the shipped empty-cache behaviour, reproduced by the table's shape rather
    /// than by a branch (W1 assumption 12).
    fn almanac<'a>(
        &'a self,
        q: AlmanacQuery,
    ) -> BoxFuture<'a, Result<Vec<AlmanacRecord>, StoreError>>;

    /// The one bucket at `level` where a `(metric, agg)` reaches its extreme over **all**
    /// history, with the bucket's own value of a second column carried alongside.
    ///
    /// `almanac:records`' read, and the shape is the answer rather than a filter over one:
    /// every record `/almanac` serves is an `ORDER BY ... LIMIT 1` — "the value and *when*
    /// it happened" — which neither [`ReadingStore::series`] nor
    /// [`ReadingStore::mean_series`] can express without returning the whole history to the
    /// caller and reducing it there. A year of daily buckets is 365 rows and a year of
    /// 1-minute buckets is 525,600, so the difference between pushing the reduction into
    /// the statement and not is the difference between a bounded read and one that is
    /// bounded by how long the station has been running.
    ///
    /// **Unbounded in time on purpose, and that is why `level` matters.** These are
    /// all-time extremes: a `since` would make them extremes-since, which is a different
    /// number. What keeps the read cheap is the level — the caller asks the **day** level
    /// for all but one record, and `observations_1d` has one row per station per day and no
    /// retention policy (`migrations/20261102042200_...sql`: "observations_1d unbounded on
    /// purpose").
    ///
    /// `None` is a station with no bucket that satisfies the query — one that has never
    /// reported, or has never reported this metric. Not an error, for
    /// [`ReadingStore::totals`]' reason: the absence of a reading is a fact about the
    /// station rather than a failure of the query, and the record is then simply absent
    /// from the response.
    ///
    /// `Err` for a `(metric, agg)` the level does not declare, which is `Fatal` for
    /// [`ReadingStore::span`]'s reason — the next call asks the same thing.
    fn extreme<'a>(
        &'a self,
        q: ExtremeQuery,
    ) -> BoxFuture<'a, Result<Option<ExtremeBucket>, StoreError>>;

    /// The extreme **raw** reading of one metric inside a bounded window.
    ///
    /// `/almanac`'s `high_solar` is the only record Go reads from the raw table rather than
    /// from an aggregate, because a daily mean is not a peak and the Go daily view carries
    /// no `max_solarwatts`; the timestamp the contract serves is a *reading's*, to the
    /// microsecond, and not a bucket's. This is that read.
    ///
    /// **The window is required, and it is the whole reason this is a second method.**
    /// `observations` has no retention policy and never will (**D-4**), so it holds every
    /// reading the station has ever produced — 6.4 million rows for one year of one
    /// station — and no index covers a metric column. An unbounded `ORDER BY solarwatts
    /// DESC LIMIT 1` is therefore a full scan of all history, every tick, forever. The
    /// caller narrows it to a window it has already found with [`ReadingStore::extreme`]
    /// over the day level, which turns the scan into one day of one station.
    ///
    /// `None` is a window with no qualifying reading, for [`ReadingStore::extreme`]'s
    /// reason.
    fn raw_extreme<'a>(
        &'a self,
        q: RawExtremeQuery,
    ) -> BoxFuture<'a, Result<Option<RawExtreme>, StoreError>>;
}

/// Both halves of the reading store, as the one handle `db:postgres` publishes.
///
/// No methods of its own, on purpose: the module documentation has the whole of why, and
/// the short version is that merging two query sets into one eight-method trait is the
/// thing **D-30** is against, while publishing two handle *types* under one exclusive
/// capability is not representable.
pub trait Store: ReadingSink + ReadingStore {}

/// Anything that is both halves is the handle, so an implementation never writes this.
impl<T> Store for T where T: ReadingSink + ReadingStore {}

impl CapabilityHandle for Arc<dyn Store> {
    /// The capability both halves share, because it is one pool seen from two ends —
    /// exactly as [`crate::Ingress`] and [`crate::ReadingStream`] share
    /// `Capability::ReadingStream`. `Access` is what distinguishes the two consumers, not
    /// the capability: W2a §4.1b writes `writer:timescale`'s requirement as
    /// `ReadingStore` **H W** and `window:rollup`'s as `ReadingStore` **H**.
    const CAPABILITY: Capability = Capability::ReadingStore;
}

/// Which level of the aggregate hierarchy a read comes from.
///
/// A closed enum rather than the `&'static str` the generated `Level` carries, so that a
/// typo is a compile error and the mapping onto a view name happens once. The four are
/// `metrics/registry.toml`'s four levels (**D-11**, extended by W4's 5-minute level); the
/// raw hypertable is deliberately **not** one of them, because every read on this trait is
/// of composable aggregate state and raw rows are the writer's business.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BucketLevel {
    /// 1-minute buckets, the only level that reads raw.
    Minute,
    /// 5-minute buckets. W4's level, which `/span` serves its default band from.
    FiveMinute,
    /// 1-hour buckets.
    Hour,
    /// 1-day buckets, in **UTC** — `time_bucket` without a zone, which is why a
    /// station-local month is stitched from day buckets plus hour and minute edges.
    Day,
}

impl BucketLevel {
    /// Every level, coarsest last.
    pub const ALL: &'static [BucketLevel] = &[
        BucketLevel::Minute,
        BucketLevel::FiveMinute,
        BucketLevel::Hour,
        BucketLevel::Day,
    ];

    /// The registry's name for this level, which is also the key into `mw_types::LEVELS`.
    pub const fn as_str(self) -> &'static str {
        match self {
            BucketLevel::Minute => "1m",
            BucketLevel::FiveMinute => "5m",
            BucketLevel::Hour => "1h",
            BucketLevel::Day => "1d",
        }
    }

    /// How long one bucket at this level covers.
    ///
    /// Exact for all four, which is the property the caller's range arithmetic needs: a
    /// `time_bucket(INTERVAL '1 day', time)` boundary is a fixed 86,400-second grid from
    /// the epoch and **not** a calendar day, so a day bucket really is a duration here
    /// even though a station's local day is not.
    pub const fn span(self) -> std::time::Duration {
        match self {
            BucketLevel::Minute => std::time::Duration::from_secs(60),
            BucketLevel::FiveMinute => std::time::Duration::from_secs(300),
            BucketLevel::Hour => std::time::Duration::from_secs(3600),
            BucketLevel::Day => std::time::Duration::from_secs(86_400),
        }
    }
}

impl std::fmt::Display for BucketLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which buckets [`ReadingStore::buckets`] should return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BucketQuery {
    /// Whose.
    pub station: mw_types::StationKey,
    /// The oldest bucket wanted, inclusive.
    pub since: chrono::DateTime<chrono::Utc>,
    /// How many to return at most, newest-biased by the `ORDER BY`.
    ///
    /// A bound rather than a convenience: the first tick after a restart asks for an hour
    /// and a tick after a long stall could ask for a week, and a `Vec` sized by how long
    /// the daemon was down is the shape that turns an outage into an allocation failure.
    pub limit: usize,
}

/// One 1-minute aggregate bucket, as composable state.
///
/// `values` is one entry per column of `mw_types::LEVELS[0].columns`, in that order, which
/// is what lets a consumer resolve a `(metric, agg)` by looking the column up once and
/// indexing thereafter. **Every value is an `f64` and none of them is a finished average**
/// — the level stores `_sum` and `_count`, or `_sin_sum`/`_cos_sum`/`_dir_count`, and the
/// finalisation is the consumer's (**D-11**, **D-13**).
///
/// `f64` for all four of the level's SQL types (`double precision`, `bigint`, `float4`,
/// `int4`) because the roll-up arithmetic is in double precision anyway (**D-14**) and a
/// count that does not fit in an `f64` exactly is a count above 2^53 in one minute. One
/// decode path rather than four is also what keeps a 624-column read from being a
/// 624-branch `match`.
#[derive(Debug, Clone, PartialEq)]
pub struct Bucket {
    /// The bucket's start instant.
    pub bucket: chrono::DateTime<chrono::Utc>,
    /// One value per declared column, in `mw_types::LEVELS[0].columns` order. `None` is a
    /// column no reading in the bucket carried.
    pub values: Vec<Option<f64>>,
}

/// One bucket of a single metric's `total`, for [`ReadingStore::series`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bucketed {
    /// The bucket's start instant.
    pub bucket: chrono::DateTime<chrono::Utc>,
    /// The bucket's total, or `None` if no reading in it carried the metric.
    pub total: Option<f64>,
}

/// One half-open bucket range at one level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    /// Which level's buckets.
    pub level: BucketLevel,
    /// The first bucket wanted, inclusive.
    pub from: chrono::DateTime<chrono::Utc>,
    /// The first bucket **not** wanted.
    pub until: chrono::DateTime<chrono::Utc>,
}

/// Which sums [`ReadingStore::totals`] should return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotalsQuery {
    /// Whose.
    pub station: mw_types::StationKey,
    /// Which metric. Must declare `Strategy::Total` at every level named below, which the
    /// implementation checks rather than assumes.
    pub metric: mw_types::MetricKey,
    /// The pieces, each answered in this order.
    pub pieces: Vec<Piece>,
}

/// Which reading [`ReadingStore::latest`] should return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestQuery {
    /// Whose.
    pub station: mw_types::StationKey,
    /// The oldest reading that would do, inclusive.
    ///
    /// W1 Decision 15's ten minutes, computed by the caller: the recency rule belongs to
    /// the contract and the store should not have a copy of it.
    pub since: chrono::DateTime<chrono::Utc>,
}

/// Which series [`ReadingStore::series`] should return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesQuery {
    /// Whose.
    pub station: mw_types::StationKey,
    /// Which metric. Must declare `Strategy::Total` at `level`.
    pub metric: mw_types::MetricKey,
    /// Which level's buckets.
    pub level: BucketLevel,
    /// The oldest bucket wanted, inclusive.
    pub since: chrono::DateTime<chrono::Utc>,
    /// How many to return at most. Bounded for [`BucketQuery::limit`]'s reason.
    pub limit: usize,
}

/// Which series [`ReadingStore::mean_series`] should return.
///
/// Carries an `until` where [`SeriesQuery`] does not, because its callers read *closed*
/// windows: the snow derivation reads each age of history from one aggregate level and
/// must stop where the next level's band begins, and the snowfall rate reads a two-minute
/// window around an instant thirty minutes ago. A caller that had to trim the tail itself would be a caller
/// paging rows across the network to drop them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeanSeriesQuery {
    /// Whose.
    pub station: mw_types::StationKey,
    /// Which metric. Must declare `Strategy::Mean` at `level`.
    pub metric: mw_types::MetricKey,
    /// Which level's buckets.
    pub level: BucketLevel,
    /// The oldest bucket wanted, inclusive.
    pub since: chrono::DateTime<chrono::Utc>,
    /// The first bucket **not** wanted, or `None` for "everything from `since` onward".
    pub until: Option<chrono::DateTime<chrono::Utc>>,
    /// How many to return at most. Bounded for [`BucketQuery::limit`]'s reason.
    pub limit: usize,
}

/// One bucket of a single metric's finalised `mean`, for [`ReadingStore::mean_series`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeanBucket {
    /// The bucket's start instant.
    pub bucket: chrono::DateTime<chrono::Utc>,
    /// `_sum / _count`, or `None` if no reading in the bucket carried the metric.
    pub mean: Option<f64>,
}

/// Why a store call failed.
///
/// Classified here rather than at the call site (§4.2), because what happens next differs:
/// a connection that died is a batch that replays, and a statement the server rejected is
/// a build that disagrees with its schema and will reject the same batch forever.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The database is unreachable, or the connection died mid-statement.
    ///
    /// The cursor does not advance, so the batch replays; the component goes to `Backoff`
    /// and `mw_spool_lag_envelopes` rises, which is the visible-and-lossless shape W3 §2.3
    /// specifies.
    #[error("the weather database could not be reached")]
    Unavailable {
        /// The cause.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },

    /// The server rejected the statement, or a value would not encode.
    ///
    /// `Fatal`: a column that is not there is not there on the next attempt either.
    ///
    /// **Known gap — the classification changes nothing today, and that is worth saying
    /// rather than discovering.** `From<StoreError> for ComponentError` wraps this in
    /// `ComponentError::tick`, whose own `Classify` is unconditionally `Retryable` and
    /// deliberately does not consult the boxed source (`mw_component::error`'s comment
    /// explains why), and `mw_supervisor::task::interpret` branches only on `Ignorable`.
    /// So a permanently-rejected batch — a `CHECK` violation, a NUL byte in a text metric
    /// — replays forever until the spool's `max_lag` abandons the cursor seven days later,
    /// exactly as a database outage would. What the variant buys today is the **log line**
    /// and the cause chain under it.
    ///
    /// Recorded the way `mw_pipeline::sink` records its own `Acked(0)` divergence, and for
    /// the same reason: the alternative is a comment that reads as a behavioural promise.
    /// Closing it needs `Sink::deliver`'s error to reach the supervisor with its concrete
    /// type intact, which is `mw-component`'s trait and `mw-supervisor`'s driver.
    #[error("the weather database rejected the write")]
    Rejected {
        /// The cause.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

impl mw_types::Classify for StoreError {
    fn class(&self) -> mw_types::Class {
        match self {
            StoreError::Unavailable { .. } => mw_types::Class::RETRYABLE,
            StoreError::Rejected { .. } => mw_types::Class::Fatal,
        }
    }
}

impl StoreError {
    /// A transient failure: the batch replays.
    pub fn unavailable<E>(source: E) -> Self
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        StoreError::Unavailable {
            source: Box::new(source),
        }
    }

    /// A permanent failure: this build and this schema disagree.
    pub fn rejected<E>(source: E) -> Self
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        StoreError::Rejected {
            source: Box::new(source),
        }
    }
}

/// A failed write is a failed occurrence, with the action named (§5.9).
///
/// `mw_pipeline::Sink` requires it: the adapter turns a sink's own error into the
/// supervisor's vocabulary, and the conversion belongs with the error rather than at the
/// one call site, so a second sink over the same store cannot word it differently.
impl From<StoreError> for crate::error::ComponentError {
    fn from(e: StoreError) -> Self {
        crate::error::ComponentError::tick("store a batch of readings", e)
    }
}

// ---------------------------------------------------------------------------------------
// `/span` — D-54 and D-55
// ---------------------------------------------------------------------------------------

/// One column of a `/span` row: a metric and how the bucket's state is combined into a
/// value.
///
/// `(MetricKey, Agg)` rather than `mw_types::Declaration`'s triple, because the window is
/// the bucket and the level already says how wide it is. The caller lists the columns the
/// frozen DTO needs; the store resolves each against the level's declared strategies, so a
/// column the registry does not carry is an error about the *request* rather than a
/// silently absent key ([`total_column`]'s reasoning in `mw_store::reader`, generalised).
pub type SpanColumn = (mw_types::MetricKey, mw_types::Agg);

/// Which buckets and which columns [`ReadingStore::span`] should return.
///
/// # `tail_start` is the whole of **D-54**
///
/// The materialised prefix is the buckets strictly **before** `tail_start`; the tail is
/// raw readings at or after it, aggregated into one bucket. The split is a parameter rather
/// than something the store computes, for the reason [`TotalsQuery`]'s pieces carry their
/// own level: only the caller knows where it put the boundary last time, which is what lets
/// it cache the prefix for 60 seconds and re-ask only for the tail.
///
/// **A cache hit is this query with `since == tail_start`.** The prefix range is then empty
/// by construction and the answer is the tail alone — so there is one method, the tail
/// always comes back with it (**D-55**: "no caller can forget it"), and the cache still
/// holds the prefix only (**D-54**).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanQuery {
    /// Whose.
    pub station: mw_types::StationKey,
    /// Which level's buckets. `/span`'s band selection is the caller's: `<= 6h` reads the
    /// 1-minute level, `<= 48h` the 5-minute, `<= 14d` the hour, and anything longer the
    /// day (`docs/legacy-api-contract.md` §2).
    pub level: BucketLevel,
    /// The oldest bucket wanted, inclusive.
    pub since: chrono::DateTime<chrono::Utc>,
    /// The first instant **not** in the materialised prefix, and the first instant that is
    /// in the tail. Bucket-aligned at `level`; see the type documentation.
    pub tail_start: chrono::DateTime<chrono::Utc>,
    /// The columns, answered in this order.
    pub columns: Vec<SpanColumn>,
    /// How many prefix buckets to return at most. Bounded for [`BucketQuery::limit`]'s
    /// reason — a year of 1-minute buckets is 525,600 rows, and the caller's own band
    /// selection is what keeps the number sane.
    pub limit: usize,
}

/// One `/span` bucket, finalised.
///
/// `values` is one entry per [`SpanQuery::columns`] member, in that order. `None` is a
/// column no reading in the bucket carried — **D-26** — and the frozen contract's zero for
/// it is produced one layer later, at the DTO.
#[derive(Debug, Clone, PartialEq)]
pub struct SpanBucket {
    /// The bucket's start instant.
    pub bucket: chrono::DateTime<chrono::Utc>,
    /// One value per requested column, in request order.
    pub values: Vec<Option<f64>>,
}

/// What one [`ReadingStore::span`] answered: the materialised prefix, the closed buckets
/// the aggregate has not caught up to yet, and the trailing partial bucket.
///
/// **Three fields rather than one concatenated list**, because the caller caches exactly one
/// of them (**D-54**). Concatenating here would make the cacheable half unrecoverable
/// without the caller re-deriving the boundary it supplied.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Span {
    /// The closed, materialised buckets in `[since, tail_start)`, oldest first.
    ///
    /// A **gap is a missing bucket**, not a zero row: the continuous aggregate produces no
    /// row for a bucket no reading fell in and this does not gap-fill, which is the frozen
    /// contract's Q-9 and the reason a client may not assume a constant interval.
    ///
    /// **Cacheable, and complete** — the only half that is either. It ends at
    /// `tail_start - width` whenever the station has data there, which is what lets a cache
    /// hit ask for everything after it.
    pub prefix: Vec<SpanBucket>,
    /// Closed buckets the continuous aggregate has not materialised yet, aggregated from
    /// raw, oldest first.
    ///
    /// **Not cacheable**, and usually empty. Every level is `materialized_only = true`
    /// (W4's own note on why: TimescaleDB cannot build an aggregate on a real-time view, so
    /// the levels cannot be stacked otherwise), and each refresh policy runs on a schedule
    /// — one minute at the two lower levels, five minutes at `1h`, **thirty** at `1d`. So
    /// between a bucket closing and its policy running, that bucket is in the view's range
    /// and not in the view. Without this field it was in neither half of the answer and
    /// simply absent from the response: `/span/720h` dropped *yesterday* for the first half
    /// hour of every UTC day, and the Go server cannot reproduce that because its views are
    /// `materialized_only = false`.
    ///
    /// Bounded, because an unbounded raw fill is the scan the aggregates exist to avoid —
    /// see `mw_store`'s `MAX_BACKFILL_BUCKETS`.
    pub backfill: Vec<SpanBucket>,
    /// The still-filling bucket at `tail_start`, aggregated from raw.
    ///
    /// `None` when no raw reading has landed in it, which is the ordinary case for a
    /// station that has stopped reporting — and is why it is an `Option` rather than a row
    /// of `None`s: an empty bucket must not appear in the response at all.
    pub tail: Option<SpanBucket>,
}

impl Span {
    /// Every bucket as one sequence, oldest first — what a response body is rendered from.
    pub fn buckets(&self) -> impl Iterator<Item = &SpanBucket> {
        self.prefix
            .iter()
            .chain(self.backfill.iter())
            .chain(self.tail.iter())
    }

    /// The buckets after the cacheable prefix, oldest first.
    ///
    /// What a cache **hit** needs: the prefix came from the cache, and this is everything
    /// the store was asked for on top of it.
    pub fn after_prefix(&self) -> impl Iterator<Item = &SpanBucket> {
        self.backfill.iter().chain(self.tail.iter())
    }
}

/// One column's composable state for one bucket: what merges exactly into a wider bucket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Partial {
    Mean { sum: f64, count: f64 },
    Min(f64),
    Max(f64),
    Total(f64),
    Circular { sin: f64, cos: f64, count: f64 },
}

impl Partial {
    /// `None` when the kinds differ, which a caller that built both from one column cannot do.
    pub fn merge(self, other: Partial) -> Option<Partial> {
        use Partial::*;
        Some(match (self, other) {
            (Mean { sum: s1, count: c1 }, Mean { sum: s2, count: c2 }) => Mean {
                sum: s1 + s2,
                count: c1 + c2,
            },
            (Min(a), Min(b)) => Min(a.min(b)),
            (Max(a), Max(b)) => Max(a.max(b)),
            (Total(a), Total(b)) => Total(a + b),
            (
                Circular {
                    sin: s1,
                    cos: k1,
                    count: c1,
                },
                Circular {
                    sin: s2,
                    cos: k2,
                    count: c2,
                },
            ) => Circular {
                sin: s1 + s2,
                cos: k1 + k2,
                count: c1 + c2,
            },
            _ => return None,
        })
    }

    /// The finished value: sum/count, the angle from atan2 in degrees 0..360, or the value.
    /// `None` for a mean or an angle over no readings.
    pub fn finish(self) -> Option<f64> {
        match self {
            Partial::Mean { count, .. } | Partial::Circular { count, .. } if count <= 0.0 => None,
            Partial::Mean { sum, count } => Some(sum / count),
            Partial::Circular { sin, cos, .. } => {
                // `rem_euclid` may round a tiny negative angle up to 360 itself.
                let deg = sin.atan2(cos).to_degrees().rem_euclid(360.0);
                Some(if deg >= 360.0 { 0.0 } else { deg })
            }
            Partial::Min(v) | Partial::Max(v) | Partial::Total(v) => Some(v),
        }
    }
}

/// Which buckets and which columns [`ReadingStore::range`] should return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeQuery {
    pub station: mw_types::StationKey,
    pub level: BucketLevel,
    /// The first bucket wanted, inclusive. Aligned at `level`.
    pub from: chrono::DateTime<chrono::Utc>,
    /// The first bucket not wanted. Aligned at `level`.
    pub until: chrono::DateTime<chrono::Utc>,
    /// The still-filling bucket's start: `now` floored at `level`. Buckets at or after it
    /// come from raw readings, like `SpanQuery::tail_start`.
    pub tail_start: chrono::DateTime<chrono::Utc>,
    pub columns: Vec<SpanColumn>,
    /// How many prefix buckets to return at most.
    pub limit: usize,
}

/// One [`ReadingStore::range`] bucket, unfinished: one entry per [`RangeQuery::columns`]
/// member, in that order, `None` where no reading in the bucket carried the column.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeBucket {
    pub bucket: chrono::DateTime<chrono::Utc>,
    pub values: Vec<Option<Partial>>,
}

/// Same three halves as [`Span`], for the same reason: only `prefix` is cacheable.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Range {
    pub prefix: Vec<RangeBucket>,
    pub backfill: Vec<RangeBucket>,
    pub tail: Option<RangeBucket>,
}

/// Which station's cached extremes [`ReadingStore::almanac`] should return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlmanacQuery {
    /// Whose.
    pub station: mw_types::StationKey,
}

/// One row of `almanac_cache`: the extreme, when it happened, and the wind direction at
/// the time where the record carries one.
///
/// `f32` rather than `f64` because the column is `real` and the contract serialises both
/// numbers as a Go `float32` — widening would change the digits Go emits for a value that
/// is not exactly representable in 24 bits of mantissa, which a frozen API cannot do (the
/// column's own comment in `migrations/`).
#[derive(Debug, Clone, PartialEq)]
pub struct AlmanacRecord {
    /// The frozen `/almanac` JSON key this row populates — `high_temp`, `low_barometer`.
    /// The table's `CHECK` is the permitted set.
    pub record: String,
    /// The extreme.
    pub value: f32,
    /// When it was observed.
    pub observed_at: chrono::DateTime<chrono::Utc>,
    /// The wind direction at the time, for the records that carry one. `None` is an absent
    /// key rather than a null (`AlmanacRecord.wind_dir` is `omitempty`).
    pub wind_dir: Option<f32>,
}

/// Which all-time extreme [`ReadingStore::extreme`] should find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtremeQuery {
    /// Whose.
    pub station: mw_types::StationKey,
    /// Which level's buckets are searched. The caller's choice and not the store's, for
    /// [`TotalsQuery`]'s reason — only the caller knows which level answers its question.
    /// `/almanac`'s rain records are the clearest case: `max_rain_hour` and `max_rain_day`
    /// are the **same** `(RainIncremental, Sum)` column at two levels, and nothing but the
    /// level distinguishes them.
    pub level: BucketLevel,
    /// The column searched, as a `(metric, agg)` the level declares.
    pub column: SpanColumn,
    /// Greatest or least.
    pub direction: Extremum,
    /// Whether a non-positive value is excluded rather than merely a NULL one.
    ///
    /// **Go's two filters, and they are not interchangeable.**
    /// `migrations/weather/030_almanac_airgradient_pm10.up.sql` writes `IS NOT NULL` for
    /// the temperature and wind records and `> 0` for the barometer, the humidity, the
    /// solar and the four particulate ones. The difference is load-bearing in one
    /// direction: a barometer that reported `0` is a sensor fault and `low_barometer` must
    /// not be it, while a genuine `low_temp` of 0°F is a January morning. Carried as a
    /// flag rather than decided here, because which of the two a record wants is the
    /// contract's and not the store's.
    pub positive_only: bool,
    /// A second column read from the **same** bucket, where the record carries one.
    ///
    /// `high_wind_speed` is the only user: the contract's `wind_dir` beside it is the
    /// bucket's circular-mean direction, which is `(WindDir, CircularMean)` at the same
    /// level. **Not the direction at the instant of the gust** — Go takes `winddir` from
    /// the same daily row (`SELECT ... max_windspeed, bucket, winddir FROM weather_1d`), so
    /// on a frozen response it is the day's mean direction and reproducing it means reading
    /// it the same way.
    pub carry: Option<SpanColumn>,
}

/// Which end of the range [`ReadingStore::extreme`] wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extremum {
    /// The greatest value — `high_temp`, `high_wind_speed`.
    Greatest,
    /// The least — `low_temp`, `low_barometer`, `low_humidity`.
    Least,
}

/// What [`ReadingStore::extreme`] answered: the bucket, its value, and the carried column.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtremeBucket {
    /// The bucket's start instant, which is the timestamp the record carries.
    pub bucket: chrono::DateTime<chrono::Utc>,
    /// The extreme.
    pub value: f64,
    /// [`ExtremeQuery::carry`]'s value in that bucket, where one was asked for and the
    /// bucket has it. `None` is an absent `wind_dir` key rather than a zero one.
    pub carried: Option<f64>,
}

/// Which raw extreme [`ReadingStore::raw_extreme`] should find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawExtremeQuery {
    /// Whose.
    pub station: mw_types::StationKey,
    /// Which raw column. One metric, not a `(metric, agg)`: a raw row holds values rather
    /// than aggregate state, so there is nothing to finalise and no strategy to resolve.
    pub metric: mw_types::MetricKey,
    /// The oldest instant searched, inclusive.
    pub since: chrono::DateTime<chrono::Utc>,
    /// The first instant **not** searched. See the method: the bound is required.
    pub until: chrono::DateTime<chrono::Utc>,
    /// Greatest or least.
    pub direction: Extremum,
    /// Whether a non-positive value is excluded — [`ExtremeQuery::positive_only`].
    pub positive_only: bool,
}

/// What [`ReadingStore::raw_extreme`] answered: the reading's instant and its value.
#[derive(Debug, Clone, PartialEq)]
pub struct RawExtreme {
    /// The reading's own `time`, to the microsecond the column stores.
    pub time: chrono::DateTime<chrono::Utc>,
    /// The extreme.
    pub value: f64,
}

/// Aeris forecast rows — `Capability::ForecastStore`.
///
/// Its own capability rather than a method on [`ReadingStore`], because the design gives it
/// one (`docs/component-model.md` §2.1) and because the two degrade independently: `/span`
/// failing and `/forecast` failing are different rows of §3.2's table, and `api:legacy`
/// declares both `Soft` so that either can be absent without the other.
///
/// # The response is a byte string, and that is **D-39**
///
/// `/forecast` returns `{"lastUpdated": <string>, "data": <the stored jsonb>}` with the
/// `jsonb` written back **verbatim** — key order is jsonb-normalised (key length, then
/// bytewise) and the numeric text is whatever was stored, so the same contract contains both
/// `0` and `0.0` (Q-13). Nothing in this program parses or re-emits it, which is how
/// PostgreSQL's own whitespace and the missing trailing newline survive. So the handle
/// returns the text and not a parsed document.
pub trait ForecastStore: Send + Sync + 'static {
    /// The newest forecast for one span, optionally for one station.
    ///
    /// `None` is "no record matched", which the frozen handler turns into a `404` with an
    /// **empty body and no `Content-Type`** (Q-11) — not an error.
    fn forecast<'a>(
        &'a self,
        q: ForecastQuery,
    ) -> BoxFuture<'a, Result<Option<Forecast>, StoreError>>;

    /// Replace one `(station, span)` forecast with freshly fetched JSON, stamping
    /// `updated_at`.
    ///
    /// The write half, added by the `aeris:forecast:*` components (M6-3) — the item that
    /// knows the queries, which is what the `lib`-level note on handle traits means by "a
    /// handle trait is a query set". It shares `Capability::ForecastStore` with the read
    /// above for [`ReadingSink`]'s reason: it is one table seen from the other end, and
    /// `Access::Read` against `Access::Write` is what distinguishes the two consumers.
    /// `api:legacy` is handed this same trait object and **cannot** reach this method with
    /// anything to write, because the only thing it has is a [`ForecastQuery`].
    ///
    /// `data` is a JSON **array** as text. Two properties of that, both load-bearing:
    ///
    /// - **It is text and not a parsed document**, because nothing in this program parses
    ///   the forecast (**D-39**). The server casts it to `jsonb` on the way in, which is
    ///   where the key normalisation and the numeric text that `/forecast` serves verbatim
    ///   come from; a `serde_json::Value` round trip here would normalise it twice and the
    ///   second normalisation would be this program's.
    /// - **It must be an array**, which the column's own
    ///   `CHECK (jsonb_typeof(data) = 'array')` enforces: `/forecast?period=N` indexes it
    ///   and its out-of-range message names `len(data) - 1`, so an object would make that
    ///   branch unexpressible. A non-array is therefore `StoreError::rejected` — a
    ///   `Fatal`, because the next fetch produces the same shape.
    ///
    /// `updated_at` is set on both the insert and the update. The table's own comment has
    /// why that is spelled out rather than left to a default: the column has a `DEFAULT`
    /// and no trigger, so an upsert that forgets it leaves the contract-visible
    /// `lastUpdated` at the row's first-insert time — a forecast that refreshes hourly and
    /// reports the day it was first fetched — and **DEV-13** makes the same column the
    /// tiebreak for an unqualified `/forecast`, so a stale value changes which row is
    /// served as well as what it claims.
    fn store_forecast<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        span_hours: u32,
        data: &'a str,
    ) -> BoxFuture<'a, Result<(), StoreError>>;
}

impl CapabilityHandle for Arc<dyn ForecastStore> {
    const CAPABILITY: Capability = Capability::ForecastStore;
}

/// Which forecast [`ForecastStore::forecast`] should return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForecastQuery {
    /// The station, when the request named one. `None` means "any station's forecast for
    /// this span", which is what the frozen handler does when neither `station_id` nor
    /// `station` is given — `First()` over a `forecast_span_hours` filter with no station
    /// predicate.
    pub station: Option<mw_types::StationKey>,
    /// `forecast_span_hours`: 24 is the hourly forecast and 240 the ten-day one. **Not a
    /// duration** — the path segment is a count of hours of total span (the endpoint's own
    /// grammar, `^\d{1,4}$`).
    pub span_hours: u32,
}

/// One stored forecast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forecast {
    /// `updated_at`, which the wrapper renders with Go's `time.Time.String()` layout.
    pub updated_at: chrono::DateTime<chrono::Utc>,
    /// The `data` column's text, exactly as PostgreSQL rendered it. See the trait
    /// documentation: this is not re-encoded anywhere.
    pub data: String,
}

/// Aeris alert rows — `Capability::AlertStore`.
///
/// **Write-only, and that is not an oversight.** W2a §2.1 lists this capability beside
/// `ForecastStore` and `SnowCache`, and `db:postgres`'s spec has carried the note that it
/// is "still absent, because `/alerts` is not carried forward (**D-69**) and a capability
/// with no consumer is a handle trait nobody has checked against a query" since M4-2. It
/// arrives here because M6-3 brings the two components that *write* alerts, and
/// `docs/reconciliation.md` **A-M6-3-1** settles that those components are in scope while
/// the endpoint is not: the alert components exist so that "alerts are failing, forecasts
/// are fine" is expressible (W2a **D-33**), which needs the fetch and the store and not a
/// reader.
///
/// So the trait has exactly the two methods the two components need. The public weather
/// page's read is [`AlertReader`], a separate capability, so that `api:legacy` holds a
/// handle that cannot write.
pub trait AlertStore: Send + Sync + 'static {
    /// Insert or revise one fetch's worth of alerts for one station.
    ///
    /// **Revise, not replace.** The Go controller upserts per alert id and never deletes on
    /// fetch, so an alert that drops out of the upstream's current response stays in the
    /// table until it expires and the sweep takes it. That is the behaviour, and it is the
    /// right one: an alert that has begun does not become untrue because the API stopped
    /// listing it, and the expiry the issuing office set is the only authority on when it
    /// stops mattering. A `DELETE`-then-`INSERT` here would make a single failed fetch
    /// erase every active warning.
    ///
    /// An **empty slice is a successful call that deletes nothing** — the ordinary case,
    /// since most stations have no active alert most of the time. It still records the
    /// fetch: every call stamps the station's `alert_fetches.fetched_at` in the same
    /// transaction as the upsert, and [`AlertReader::current_alerts`] shows only the alerts
    /// the latest fetch contained. That is how an early cancellation leaves the page without
    /// deleting a row.
    ///
    /// `Ok(n)` is the number of rows written, for the component's log line and its metric.
    fn store_alerts<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        alerts: &'a [Alert],
    ) -> BoxFuture<'a, Result<u64, StoreError>>;

    /// Delete every alert that expired before `cutoff`, returning how many went.
    ///
    /// `aeris:alerts:gc`'s whole body. The cutoff is computed by the **caller** for
    /// [`LatestQuery::since`]'s reason: twenty-four hours past expiry is a retention
    /// decision and the store should not hold a copy of it.
    ///
    /// An alert with **no** expiry is never swept. `expires_at < $1` already has that
    /// property in SQL — a NULL comparison is NULL and a NULL predicate does not delete —
    /// and it is stated here because the obvious "sweep anything old" rewrite over
    /// `fetched_at` does not, and an alert the upstream declined to put an expiry on is the
    /// one alert an operator would least like to lose.
    fn sweep_expired_alerts<'a>(
        &'a self,
        cutoff: chrono::DateTime<chrono::Utc>,
    ) -> BoxFuture<'a, Result<u64, StoreError>>;
}

impl CapabilityHandle for Arc<dyn AlertStore> {
    const CAPABILITY: Capability = Capability::AlertStore;
}

/// The alerts the public weather page shows — `Capability::AlertReader`.
///
/// `AlertStore` is write-only on purpose and stays so; this is the read its doc comment
/// anticipated, as a separate trait so that `api:legacy` is handed a handle that cannot
/// write. It returns [`Alert`]s, the same rows `store_alerts` takes.
pub trait AlertReader: Send + Sync + 'static {
    /// The alerts for one station that its most recent successful fetch listed and that
    /// have not expired by `now` (`expires_at` NULL or later than `now`).
    ///
    /// Ordered by `begins_at` (NULL first: no start is already in effect), then
    /// `expires_at` (NULL last), then `alert_id`. A station that has never been fetched has
    /// none. Levels are not known here — they live in `data` — so the caller filters and
    /// sorts by level.
    fn current_alerts<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        now: chrono::DateTime<chrono::Utc>,
    ) -> BoxFuture<'a, Result<Vec<Alert>, StoreError>>;
}

impl CapabilityHandle for Arc<dyn AlertReader> {
    const CAPABILITY: Capability = Capability::AlertReader;
}

/// One alert, as [`AlertStore::store_alerts`] takes it.
///
/// The four promoted strings and the three timestamps are columns; everything else the
/// upstream sent is `data`. The split is the Go row's and the reason is a list view that
/// does not parse `jsonb` per row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    /// The upstream's own identifier, which is what makes a revision an update rather than
    /// a duplicate. Half of the natural key; the station is the other half.
    pub alert_id: String,
    /// When the issuing office published it. `None` for an upstream that omitted it, which
    /// is a NULL and not the epoch.
    pub issued_at: Option<chrono::DateTime<chrono::Utc>>,
    /// When the alert takes effect.
    pub begins_at: Option<chrono::DateTime<chrono::Utc>>,
    /// When it stops applying. The sweep's column; `None` is an alert that is never swept.
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
    /// `details.name` — "Winter Storm Warning".
    pub name: String,
    /// `details.color` — the upstream's RGB hex, without a `#`.
    pub color: String,
    /// `details.body` — the summary.
    pub body: String,
    /// `details.bodyFull` — the whole product text.
    pub body_full: String,
    /// The entire upstream alert object, as JSON **text**.
    ///
    /// Text and not a parsed document for [`ForecastStore::store_forecast`]'s reason, with
    /// one difference: it is an **object** here and an array there, because `/alerts` paged
    /// over a list of these and each row is one. The column's
    /// `CHECK (jsonb_typeof(data) = 'object')` is what makes a mistake a refusal.
    pub data: String,
}

/// The snow totals, increments, estimates and events — `Capability::SnowCache`.
///
/// One row per station and every column `NOT NULL DEFAULT 0`, because `/snow` emits all
/// seven numbers unconditionally and a configured-but-never-reporting gauge returns an
/// all-zero object with status 200 (fixture `snow-device-never-reported`). There is
/// deliberately **no recency filter**: an offline gauge returns its last known depth
/// indefinitely, which is part of the contract (fixture `snow-device-stale`).
pub trait SnowCache: Send + Sync + 'static {
    /// One station's cached snow figures, or `None` for a station with no row.
    ///
    /// `None` and an all-zero row are different facts and the handler treats them the same
    /// way, which is the contract's: both render as seven zeros. They are distinguished
    /// here anyway, because "the gauge has a row of zeros" and "nothing has ever written a
    /// row" are different operational states and collapsing them in the handle would make
    /// the second unobservable.
    fn totals<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
    ) -> BoxFuture<'a, Result<Option<SnowTotals>, StoreError>>;

    /// Write the columns one component owns, leaving every other column alone.
    ///
    /// **A patch and not a row**: a `None` field is "leave it", and the implementation
    /// coalesces it against the stored value. That is what lets a tick that found no
    /// reading leave the stored depth alone while it writes the totals.
    ///
    /// Which component writes the row is [`SnowPatch`]'s documentation.
    ///
    /// `source_through` is the newest bucket the computation consumed, or `None` to leave
    /// it. It is **not** a recency filter and must never become one: `/snow` has none and
    /// must not acquire one (W1 Decision 16, fixture `snow-device-stale`), so this column
    /// is for the management UI's per-tier age and for nothing a response branches on.
    fn store_totals<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        patch: SnowPatch,
    ) -> BoxFuture<'a, Result<(), StoreError>>;

    /// Replace the estimates in `[from, until)` with `rows`, in one transaction.
    ///
    /// Delete-then-insert rather than upsert, and the reason is that a pass can produce
    /// **fewer** rows than it replaces: a bucket read as a dropout is not in the series, so
    /// an upsert would leave its old estimate behind. One transaction, because the window
    /// is empty between the two statements and a chart read in that gap would lose the
    /// newest day of its line.
    ///
    /// `until` is **exclusive** and `None` is "everything from `from` onward", which is
    /// what `snow:depth` passes: it re-derives a trailing window that ends at the present.
    ///
    /// `rows` must be sorted by bucket and must all lie inside the window; the
    /// implementation does not sort them, because the derivation's output is already in
    /// order and a re-sort here would hide a caller that had lost it.
    fn replace_estimates<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        from: chrono::DateTime<chrono::Utc>,
        until: Option<chrono::DateTime<chrono::Utc>>,
        rows: &'a [DepthEstimate],
    ) -> BoxFuture<'a, Result<(), StoreError>>;

    /// The mean estimate per bucket of `width` over `[from, until)`, oldest first, keyed
    /// by the bucket's start. Buckets with no estimate are absent.
    ///
    /// `/span`'s read: the estimates are stored at the cadence they were derived at, and
    /// a chart range is served at its own.
    fn estimate_series<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        from: chrono::DateTime<chrono::Utc>,
        until: chrono::DateTime<chrono::Utc>,
        width: std::time::Duration,
    ) -> BoxFuture<'a, Result<Vec<DepthEstimate>, StoreError>>;

    /// Where `snow:depth`'s walk over this gauge's depth has got to, and the state it was
    /// in there. `None` for a gauge it has never derived.
    fn walk_checkpoint<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
    ) -> BoxFuture<'a, Result<Option<WalkCheckpoint>, StoreError>>;

    /// Replace every increment **after** `after` with `rows`, and store `checkpoint`, in
    /// one transaction.
    ///
    /// One transaction because the two are one fact: the rows after the checkpoint are what
    /// the walk counts when it resumes from the checkpoint's state, so a checkpoint stored
    /// without its rows would resume a walk whose earlier output was never written.
    fn replace_increments<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        after: chrono::DateTime<chrono::Utc>,
        rows: &'a [SnowIncrement],
        checkpoint: WalkCheckpoint,
    ) -> BoxFuture<'a, Result<(), StoreError>>;

    /// Every increment at or after `from`, oldest first.
    fn increments_since<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        from: chrono::DateTime<chrono::Utc>,
    ) -> BoxFuture<'a, Result<Vec<SnowIncrement>, StoreError>>;

    /// Replace one `(station, hours)` window's classified events, in one transaction.
    ///
    /// Wholesale for [`SnowCache::replace_estimates`]' reason — a pass can detect fewer
    /// segments than the last one — and transactional for the same reason: the website's
    /// accumulation bands read this table, and a reader between the delete and the insert
    /// would draw an empty chart.
    fn replace_events<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        hours: u32,
        events: &'a [SnowEvent],
    ) -> BoxFuture<'a, Result<(), StoreError>>;
}

impl CapabilityHandle for Arc<dyn SnowCache> {
    const CAPABILITY: Capability = Capability::SnowCache;
}

/// The all-time extremes `/almanac` serves — `Capability::AlmanacCache`.
///
/// **Write-only, for [`AlertStore`]'s reason and with the same consequence.** The read half
/// is [`ReadingStore::almanac`], which the frozen handler has used since M4-2 and which is
/// keyed exactly the way the aggregate reads beside it are. Adding a read here would be a
/// second query answering the same question, on the one endpoint whose contract is that
/// there is only ever one answer (W1 assumption 12) — so this trait has the single method
/// its single caller needs and nothing else.
///
/// # Why this capability exists at all
///
/// It is the gap this trait was written to close. W2a §2.1 names `almanac_cache` as one of
/// the two precomputed caches and gives `snow_totals_cache` four components that maintain
/// it; nothing in the plan ever owned the other one. The consequence was not a wrong
/// number: `almanac_cache` stayed empty, [`ReadingStore::almanac`] correctly returned no
/// rows, and `/almanac` correctly served `{}` with a `200` — a frozen endpoint answering
/// successfully with nothing in it, for as long as nobody compared it against the Go
/// server. `docs/reconciliation.md` **A-M7-6-1** records it.
pub trait AlmanacCache: Send + Sync + 'static {
    /// Replace one station's cached extremes with `records`, returning how many rows were
    /// written.
    ///
    /// **Replace, not revise**, which is the opposite of [`AlertStore::store_alerts`] and
    /// is right for the opposite reason. An alert that drops out of an upstream response
    /// has not stopped being true; a record that is no longer the extreme **has**. Go
    /// writes `DELETE FROM almanac_cache WHERE stationname = $1` and then inserts what it
    /// found, so a record whose source column has been dropped from the schema or whose
    /// history has aged out of the level disappears rather than being served forever — and
    /// an upsert-only writer would turn the cache into a high-water mark that no correction
    /// can ever lower.
    ///
    /// **One transaction.** A delete that commits without its inserts is the `{}` this
    /// capability exists to make impossible, and `/almanac` is served from exactly these
    /// rows with no fallback.
    ///
    /// **An empty slice writes nothing and deletes nothing**, and this is the one place the
    /// implementation deliberately departs from Go's function. Go's `DELETE` runs
    /// unconditionally, so a refresh that computes no record empties the cache — which is
    /// indistinguishable, on the response, from the state this whole capability was added
    /// to fix. A station with history always produces records, so an empty set means the
    /// history read answered nothing; that is a fact about the read, not a new fact about
    /// the extremes, and the right response to it is to leave the last known records in
    /// place and say so in a log line. The caller does the saying.
    fn replace_almanac<'a>(
        &'a self,
        station: &'a mw_types::StationKey,
        records: &'a [AlmanacRecord],
    ) -> BoxFuture<'a, Result<u64, StoreError>>;
}

impl CapabilityHandle for Arc<dyn AlmanacCache> {
    const CAPABILITY: Capability = Capability::AlmanacCache;
}

/// The columns of one `snow_totals_cache` row that one write carries.
///
/// Every field is `None` by default ([`SnowPatch::NOTHING`]) and a `Some` is a column this
/// write sets. Which component writes which, from `docs/component-model.md` §4.3:
///
/// | Component | Trigger | Columns |
/// |---|---|---|
/// | `snow:depth` | `Every { 30 s }` | every column |
/// | `snow:events` | `Every { 15 min }` | *none* — it writes `snow_events` |
///
/// The five snowfall totals are sums over one list of counted snowfall (`snow_increments`),
/// which is why one component writes them all: they cannot then disagree with each other.
///
/// **A `None` is "leave it", which is also how a failed sub-computation is reported.** The
/// Go cache refresh reads its own previous row and writes the old value back when a
/// calculation fails (`internal/snow/cache.go`'s three `keeping previous value` branches),
/// which needs a read, a decision and a write where this needs an absence. Same behaviour,
/// one fewer round trip, and no window in which the component holds a value it is about to
/// overwrite with itself.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SnowPatch {
    /// `snowdepth`, inches — the gauge's current depth.
    pub depth: Option<f32>,
    /// `snowtoday`, inches — new snow since the station's local midnight.
    pub today: Option<f32>,
    /// `snowlast24`, inches.
    pub last24: Option<f32>,
    /// `snowlast72`, inches.
    pub last72: Option<f32>,
    /// `snowseason`, inches.
    pub season: Option<f32>,
    /// `snowstorm`, inches.
    pub storm: Option<f32>,
    /// `snowfallrate`, inches per hour.
    pub fall_rate: Option<f32>,
    /// `source_through` — the newest bucket this computation consumed.
    pub source_through: Option<chrono::DateTime<chrono::Utc>>,
}

impl SnowPatch {
    /// A patch that writes no column — the base every caller spreads over.
    ///
    /// Named rather than written as `SnowPatch::default()` at a call site, because "every
    /// column I do not own is deliberately absent" is a statement and `default()` is not.
    ///
    /// **It is a base, not a message.** An earlier version of this comment claimed it
    /// stamps `computed_at` so that "a tick that found nothing to compute is
    /// distinguishable from a component that is not running"; it does not, because
    /// [`SnowPatch::is_empty`] is true of it and every caller skips the write. That
    /// distinction is the supervisor's — `mw_component_ticks_total{outcome="ok"}` and the
    /// component's `last_run` both move on a tick that computed nothing — and putting a
    /// second answer to it in a cache row would be the two-places defect this type exists
    /// to avoid.
    pub const NOTHING: Self = Self {
        depth: None,
        today: None,
        last24: None,
        last72: None,
        season: None,
        storm: None,
        fall_rate: None,
        source_through: None,
    };

    /// Whether this patch carries any column at all.
    ///
    /// `source_through` counts. It is a column like any other and a patch that carries only
    /// it is a tick that learned which bucket it had consumed and nothing else — which is
    /// exactly what the management UI's per-tier age reads, so dropping it would make
    /// [`SnowPatch::NOTHING`]'s documented purpose unreachable.
    pub fn is_empty(&self) -> bool {
        self.depth.is_none()
            && self.today.is_none()
            && self.last24.is_none()
            && self.last72.is_none()
            && self.season.is_none()
            && self.storm.is_none()
            && self.fall_rate.is_none()
            && self.source_through.is_none()
    }
}

/// One `snow_depth_estimates` row: the snow depth with the gauge's dips erased, in
/// **inches**.
///
/// Inches and not the millimetres `observations.snowdepth` carries, which is Q-4's unit
/// split arriving one layer earlier than the DTO: `/span` serves this series in inches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthEstimate {
    /// The bucket: a 5-minute one, or an hourly or daily one for history older than the
    /// finer level is retained.
    pub bucket: chrono::DateTime<chrono::Utc>,
    /// The estimated depth, inches.
    pub depth_in: f32,
}

/// One counted rise in snow depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowIncrement {
    /// The bucket the rise was counted in.
    pub at: chrono::DateTime<chrono::Utc>,
    /// Millimetres.
    pub amount_mm: f32,
}

/// Where the walk that counts a gauge's snowfall has got to: a `snow_increment_progress`
/// row.
///
/// Every increment at or before `at` is final. The other three fields are the walk's own
/// state after the last depth at or before `at`, which is what lets the next pass resume
/// the same walk rather than start a new one. Plain data here; `mw-pipeline`'s
/// `snow::threshold::Walk` is what gives the fields their meaning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkCheckpoint {
    /// The instant the walk is final through.
    pub at: chrono::DateTime<chrono::Utc>,
    /// The level the next rise is measured from, millimetres. `None` before any depth.
    pub baseline_mm: Option<f64>,
    /// The last depth the walk saw, millimetres. `None` before any depth.
    pub previous_mm: Option<f64>,
    /// Whether a rise was being counted.
    pub counting: bool,
}

/// One classified segment of the depth series — a `snow_events` row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowEvent {
    /// When the segment starts.
    pub start: chrono::DateTime<chrono::Utc>,
    /// When it ends.
    pub end: chrono::DateTime<chrono::Utc>,
    /// What kind of segment it is.
    pub class: EventClass,
    /// The smoothed depth at the start, **millimetres**.
    pub start_depth_mm: f32,
    /// The smoothed depth at the end, millimetres.
    pub end_depth_mm: f32,
    /// How much snow it contributed, millimetres. `None` for the two classes that
    /// contribute none, which the table's own `CHECK` ties to `class`.
    pub accumulation_mm: Option<f32>,
}

/// What a segment of the depth series turned out to be.
///
/// The four classes of `internal/snow/pelt_computer.go`'s `classifySegments`, which are the
/// `snow_events.event_type` `CHECK`'s four values. A closed enum rather than a string for
/// [`Capability`]'s reason: which classes contribute snow is a decision, and a fifth one
/// would have to be made here, in the classifier, and in the migration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventClass {
    /// The depth rose and stayed up. Contributes its **net** change.
    Accumulation,
    /// Neither a rise nor a fall worth the threshold. Contributes nothing.
    Plateau,
    /// The depth fell past the threshold — wind, melt or settling. Contributes nothing.
    Redistribution,
    /// The depth rose past the threshold and came most of the way back. Contributes its
    /// **maximum** rise, not its net: a drift that blew in and blew out still fell as snow.
    SpikeThenSettle,
}

impl EventClass {
    /// The `event_type` column's value, which is also the log field.
    pub const fn as_str(self) -> &'static str {
        match self {
            EventClass::Accumulation => "accumulation",
            EventClass::Plateau => "plateau",
            EventClass::Redistribution => "redistribution",
            EventClass::SpikeThenSettle => "spike_then_settle",
        }
    }

    /// Whether this class carries an accumulation, which the table ties to the column's
    /// nullability.
    pub const fn contributes(self) -> bool {
        matches!(self, EventClass::Accumulation | EventClass::SpikeThenSettle)
    }
}

/// One `snow_totals_cache` row.
///
/// **Inches**, which is the `/snow` contract's unit — not the millimetres `snowdepth`
/// carries on `/latest` (Q-4, and the table's own `COMMENT`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SnowTotals {
    /// `computed_at`: when the `snow:*` components last wrote this row.
    ///
    /// Not part of the frozen body -- `/snow` has no field for it -- and read because it is
    /// the identity of the bytes, which is what **DEV-1**'s additive `ETag` on this
    /// endpoint needs. `source_through` is the other staleness column and is deliberately
    /// **not** read: `/snow` has no recency filter and must not acquire one (fixture
    /// `snow-device-stale`), so a value nothing may act on is a value nothing should carry.
    pub computed_at: chrono::DateTime<chrono::Utc>,
    /// `snowdepth`, inches.
    pub depth: f32,
    /// `snowtoday`.
    pub today: f32,
    /// `snowlast24`.
    pub last24: f32,
    /// `snowlast72`.
    pub last72: f32,
    /// `snowseason`.
    pub season: f32,
    /// `snowstorm`.
    pub storm: f32,
    /// `snowfallrate`.
    pub fall_rate: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use mw_types::{Class, Classify};

    #[test]
    fn merged_means_are_the_sum_of_sums_over_the_sum_of_counts() {
        let a = Partial::Mean {
            sum: 30.0,
            count: 3.0,
        };
        let b = Partial::Mean {
            sum: 10.0,
            count: 7.0,
        };
        let merged = a.merge(b).expect("same kind");
        assert_eq!(
            merged,
            Partial::Mean {
                sum: 40.0,
                count: 10.0
            }
        );
        assert_eq!(merged.finish(), Some((30.0 + 10.0) / (3.0 + 7.0)));
    }

    #[test]
    fn min_max_and_total_merge_as_their_names_say() {
        assert_eq!(
            Partial::Min(3.0).merge(Partial::Min(-1.0)),
            Some(Partial::Min(-1.0))
        );
        assert_eq!(
            Partial::Max(3.0).merge(Partial::Max(-1.0)),
            Some(Partial::Max(3.0))
        );
        assert_eq!(
            Partial::Total(0.25).merge(Partial::Total(0.5)),
            Some(Partial::Total(0.75))
        );
        assert_eq!(Partial::Min(-1.0).finish(), Some(-1.0));
        assert_eq!(Partial::Max(3.0).finish(), Some(3.0));
        assert_eq!(Partial::Total(0.75).finish(), Some(0.75));
    }

    #[test]
    fn a_circular_mean_merges_across_north() {
        let at = |deg: f64| Partial::Circular {
            sin: deg.to_radians().sin(),
            cos: deg.to_radians().cos(),
            count: 1.0,
        };
        let d = at(350.0)
            .merge(at(10.0))
            .and_then(Partial::finish)
            .expect("two readings");
        assert!((0.0..360.0).contains(&d), "{d}");
        assert!(d.min(360.0 - d) < 1e-9, "{d}");

        let east = at(80.0)
            .merge(at(100.0))
            .and_then(Partial::finish)
            .expect("two readings");
        assert!((east - 90.0).abs() < 1e-9, "{east}");
        let west = at(260.0)
            .merge(at(280.0))
            .and_then(Partial::finish)
            .expect("two readings");
        assert!((west - 270.0).abs() < 1e-9, "{west}");
    }

    #[test]
    fn a_mean_or_angle_over_no_readings_has_no_value() {
        assert_eq!(
            Partial::Mean {
                sum: 0.0,
                count: 0.0
            }
            .finish(),
            None
        );
        assert_eq!(
            Partial::Circular {
                sin: 0.0,
                cos: 0.0,
                count: 0.0
            }
            .finish(),
            None
        );
    }

    #[test]
    fn different_kinds_do_not_merge() {
        assert_eq!(
            Partial::Mean {
                sum: 1.0,
                count: 1.0
            }
            .merge(Partial::Max(1.0)),
            None
        );
        assert_eq!(Partial::Min(1.0).merge(Partial::Max(1.0)), None);
    }

    #[test]
    fn a_dead_connection_replays_and_a_rejected_statement_does_not() {
        assert_eq!(
            StoreError::unavailable(std::io::Error::other("connection reset")).class(),
            Class::RETRYABLE
        );
        assert_eq!(
            StoreError::rejected(std::io::Error::other("column \"snowdepth\" does not exist"))
                .class(),
            Class::Fatal
        );
    }

    #[test]
    fn a_store_failure_keeps_its_chain() {
        let e = StoreError::unavailable(std::io::Error::other("no route to host"));
        assert_eq!(
            mw_types::DisplayChain(&e).to_string(),
            "the weather database could not be reached: no route to host"
        );
    }
}
