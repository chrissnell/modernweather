//! `GET /data/v2/stations/{station}/history`: a station's readings over a time range, one
//! column per metric and aggregate.
//!
//! The table is chosen from the range's length as `/span` chooses it, then moved coarser
//! while it no longer holds the range's start. Its buckets carry mergeable state, so a
//! `step` that is a whole multiple of the table's bucket merges them exactly. The still-
//! filling bucket is always read from raw readings, so the newest point is current.
//!
//! [`plan`] and [`read`] are the query layer; the JSON handler and the gRPC service both
//! call them.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::Response;
use chrono::{DateTime, Duration, Utc};
use mw_component::{
    BucketLevel, DepthEstimate, Partial, Range, RangeBucket, RangeQuery, ReadingStore, SpanColumn,
};
use mw_pipeline::derived::{bucket_inputs, from_means};
use mw_types::units::UnitChoice;
use mw_types::{
    Agg, DerivedMeta, MetricKey, MetricMeta, StationKey, Strategy, Unit, DERIVED, LEVELS, METRICS,
};
use serde::{Serialize, Serializer};

use crate::component::{Ask, Handlers};
use crate::config::StationView;
use crate::error::ApiError;
use crate::history_cache::Key;
use crate::params::{self, aggregate_name, Query, AGGREGATES};
use crate::reading::{number, rfc3339};
use crate::reply::{self, Tag};

/// The most points one response carries.
pub const MAX_POINTS: i64 = 10_000;
/// The most level buckets one store query asks for: `mw-store`'s own row bound.
const STORE_ROWS: i64 = 10_000;

pub const UNAVAILABLE: &str = "Weather history is unavailable right now.";

/// How long each table keeps its buckets: the retention policies in
/// `migrations/20261102042200_reassert_aggregate_indexes_and_policies.sql:72-74`. The daily
/// table is kept forever.
const RETENTION_DAYS: [(BucketLevel, Option<i64>); 4] = [
    (BucketLevel::Minute, Some(7)),
    (BucketLevel::FiveMinute, Some(14)),
    (BucketLevel::Hour, Some(90)),
    (BucketLevel::Day, None),
];

fn retention(level: BucketLevel) -> Option<Duration> {
    RETENTION_DAYS
        .iter()
        .find(|(l, _)| *l == level)
        .and_then(|(_, d)| *d)
        .map(Duration::days)
}

fn width(level: BucketLevel) -> Duration {
    Duration::seconds(level.span().as_secs() as i64)
}

fn coarser(level: BucketLevel) -> Option<BucketLevel> {
    let i = BucketLevel::ALL.iter().position(|l| *l == level)?;
    BucketLevel::ALL.get(i + 1).copied()
}

fn level_name(level: BucketLevel) -> &'static str {
    match level {
        BucketLevel::Minute => "1-minute",
        BucketLevel::FiveMinute => "5-minute",
        BucketLevel::Hour => "1-hour",
        BucketLevel::Day => "1-day",
    }
}

/// `/span`'s band: up to 6 hours the 1-minute table, up to 2 days the 5-minute, up to 14
/// days the hourly, else the daily.
fn band(span: Duration) -> BucketLevel {
    if span <= Duration::hours(6) {
        BucketLevel::Minute
    } else if span <= Duration::hours(48) {
        BucketLevel::FiveMinute
    } else if span <= Duration::days(14) {
        BucketLevel::Hour
    } else {
        BucketLevel::Day
    }
}

/// The table a range reads: the band for its length, moved coarser while that table no
/// longer holds `from`.
pub fn choose(span: Duration, from: DateTime<Utc>, now: DateTime<Utc>) -> BucketLevel {
    let mut level = band(span);
    while let (Some(kept), Some(next)) = (retention(level), coarser(level)) {
        if from >= now - kept {
            break;
        }
        level = next;
    }
    level
}

/// How many of `level`'s buckets make one `asked` step.
pub fn step(asked: Duration, level: BucketLevel) -> Result<u32, ApiError> {
    let (w, s) = (width(level).num_seconds(), asked.num_seconds());
    if s < w || s % w != 0 {
        let examples = match level {
            BucketLevel::Minute => "step=1m or step=5m",
            BucketLevel::FiveMinute => "step=5m or step=15m",
            BucketLevel::Hour => "step=1h or step=6h",
            BucketLevel::Day => "step=1d or step=7d",
        };
        let name = level_name(level);
        return Err(bad(format!(
            "This range is read from {name} readings. Use a step that is a whole number of \
             {name} steps, such as {examples}."
        )));
    }
    u32::try_from(s / w).map_err(|_| too_many_points())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepUnit {
    Minute,
    Hour,
    Day,
}

/// A step as it is reported: minutes below a whole hour, hours below a whole day, else days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Step {
    pub count: u32,
    pub unit: StepUnit,
}

impl Step {
    pub fn of(d: Duration) -> Self {
        let minutes = d.num_minutes();
        let (count, unit) = if minutes % (24 * 60) == 0 {
            (minutes / (24 * 60), StepUnit::Day)
        } else if minutes % 60 == 0 {
            (minutes / 60, StepUnit::Hour)
        } else {
            (minutes, StepUnit::Minute)
        };
        Self {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            unit,
        }
    }

    pub fn duration(self) -> Duration {
        let n = i64::from(self.count);
        match self.unit {
            StepUnit::Minute => Duration::minutes(n),
            StepUnit::Hour => Duration::hours(n),
            StepUnit::Day => Duration::days(n),
        }
    }
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let unit = match self.unit {
            StepUnit::Minute => "m",
            StepUnit::Hour => "h",
            StepUnit::Day => "d",
        };
        write!(f, "{}{unit}", self.count)
    }
}

impl Serialize for Step {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

/// The buckets a request covers: `[from, to)` on the step grid, read from `level` and
/// merged `per_step` at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub level: BucketLevel,
    pub step: Step,
    pub per_step: u32,
    pub points: usize,
}

impl Window {
    /// The start of each point, oldest first.
    pub fn times(&self) -> Vec<DateTime<Utc>> {
        let step = self.step.duration();
        (0..self.points)
            .map(|i| self.from + step * i as i32)
            .collect()
    }
}

/// The table, the step and the aligned range for `[from, to)`.
pub fn window(
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    asked: Option<Duration>,
    now: DateTime<Utc>,
) -> Result<Window, ApiError> {
    let span = to - from;
    let level = choose(span, from, now);
    let (per_step, step_len) = match asked {
        None => (1, width(level)),
        Some(asked) if asked < width(level) && level != band(span) => {
            return Err(kept_too_short(asked, level))
        }
        Some(asked) => (step(asked, level)?, asked),
    };
    let aligned = floor(from, step_len).zip(ceil(to, step_len));
    let (from, to) = aligned.ok_or_else(|| bad("That step is too large.".into()))?;
    let points = (to - from).num_seconds() / step_len.num_seconds();
    if points > MAX_POINTS {
        return Err(too_many_points());
    }
    Ok(Window {
        from,
        to,
        level,
        step: Step::of(step_len),
        per_step,
        points: points as usize,
    })
}

/// A step finer than the table the range was moved to: name the table that would have
/// served it, how long it keeps buckets, and the finest step that works.
fn kept_too_short(asked: Duration, level: BucketLevel) -> ApiError {
    let serving = BucketLevel::ALL
        .iter()
        .rev()
        .copied()
        .find(|l| *l < level && asked.num_seconds() % width(*l).num_seconds() == 0)
        .unwrap_or(BucketLevel::Minute);
    let days = retention(serving).map_or(0, |d| d.num_days());
    bad(format!(
        "{} readings are kept for {days} days. Use step={} for this range.",
        level_name(serving),
        Step::of(width(level))
    ))
}

/// `t` floored onto the `step` grid from the epoch, as `time_bucket` floors it. `None`
/// past the representable range.
fn floor(t: DateTime<Utc>, step: Duration) -> Option<DateTime<Utc>> {
    let secs = t.timestamp();
    DateTime::from_timestamp(secs - secs.rem_euclid(step.num_seconds()), 0)
}

fn ceil(t: DateTime<Utc>, step: Duration) -> Option<DateTime<Utc>> {
    let f = floor(t, step)?;
    if f == t {
        Some(t)
    } else {
        f.checked_add_signed(step)
    }
}

/// A history request's parameters, before the station is known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Request {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    /// Shorthand for `from = to - range`.
    pub range: Option<Duration>,
    pub step: Option<Duration>,
    pub metrics: Option<Vec<&'static str>>,
    pub aggregates: Option<Vec<Strategy>>,
}

impl Request {
    pub fn parse(q: &Query) -> Result<Self, ApiError> {
        Ok(Self {
            from: params::instant(q, "from")?,
            to: params::instant(q, "to")?,
            range: params::duration(q, "range")?,
            step: params::duration(q, "step")?,
            metrics: params::metrics(q)?,
            aggregates: params::aggregates(q)?,
        })
    }

    /// `[from, to)` as asked: `to` defaults to now, `from` to a day before `to`.
    pub fn bounds(&self, now: DateTime<Utc>) -> Result<(DateTime<Utc>, DateTime<Utc>), ApiError> {
        let to = self.to.unwrap_or(now);
        let from = match (self.from, self.range) {
            (Some(_), Some(_)) => return Err(bad("Use from or range, not both.".into())),
            (Some(from), None) => from,
            (None, Some(range)) => to
                .checked_sub_signed(range)
                .ok_or_else(|| bad("That range is too long.".into()))?,
            (None, None) => to
                .checked_sub_signed(Duration::hours(24))
                .ok_or_else(|| bad("to is out of range.".into()))?,
        };
        if from >= to {
            return Err(bad("from must be before to.".into()));
        }
        Ok((from, to))
    }
}

/// Where one metric's history comes from.
#[derive(Debug, Clone, Copy)]
pub enum Source {
    Stored(&'static MetricMeta),
    /// Computed per step from the means of the stored metrics it is a function of.
    Means(&'static DerivedMeta, &'static [MetricKey]),
    /// A snow gauge's depth with its dips erased, as `snow:depth` stored it.
    SnowEstimates(&'static DerivedMeta),
}

/// The snow gauge's dip-erased depth is the history of this derived metric.
const SNOW_ESTIMATES: &str = "snow_depth_corrected";

/// The finest cadence `snow:depth` stores an estimate at.
const ESTIMATE_WIDTH: Duration = Duration::minutes(5);

/// Where `key`'s history comes from; `None` for a derived metric that has none.
fn source(key: &str) -> Result<Option<Source>, ApiError> {
    if let Some(m) = METRICS.iter().find(|m| m.name == key) {
        return Ok(Some(Source::Stored(m)));
    }
    let d = DERIVED
        .iter()
        .find(|d| d.name == key)
        .ok_or_else(|| bad(format!("There is no metric called '{key}'.")))?;
    Ok(if key == SNOW_ESTIMATES {
        Some(Source::SnowEstimates(d))
    } else {
        bucket_inputs(key).map(|inputs| Source::Means(d, inputs))
    })
}

/// Whether the derived metric `key` has a history, which is served as its `mean`.
pub fn derived_has_history(key: &str) -> bool {
    matches!(
        source(key),
        Ok(Some(Source::Means(..) | Source::SnowEstimates(_)))
    )
}

/// One metric's columns.
#[derive(Debug, Clone)]
pub struct SeriesPlan {
    pub key: &'static str,
    pub source: Source,
    pub aggregates: Vec<Strategy>,
}

/// Everything [`read`] needs: the window, the columns and the still-filling bucket.
#[derive(Debug, Clone)]
pub struct Plan {
    pub station: i64,
    pub key: StationKey,
    pub window: Window,
    /// `now` floored at the window's level.
    pub tail_start: DateTime<Utc>,
    /// Leave out a series with no value in the window: set when the metrics were not
    /// asked for, so the answer is what the station recorded.
    pub only_recorded: bool,
    pub series: Vec<SeriesPlan>,
}

impl Plan {
    /// Every column the series read, each once: a stored metric's aggregates and a
    /// derived metric's inputs' means.
    pub fn columns(&self) -> Vec<SpanColumn> {
        let mut out: Vec<SpanColumn> = Vec::new();
        let mut add = |c: SpanColumn| {
            if !out.contains(&c) {
                out.push(c);
            }
        };
        for s in &self.series {
            match s.source {
                Source::Stored(m) => {
                    for a in &s.aggregates {
                        add((m.key, Agg::of_strategy(*a)));
                    }
                }
                Source::Means(_, inputs) => {
                    for k in inputs {
                        if keeps_mean(*k, self.window.level) {
                            add((*k, Agg::Mean));
                        }
                    }
                }
                Source::SnowEstimates(_) => {}
            }
        }
        out
    }

    fn reads_estimates(&self) -> bool {
        self.series
            .iter()
            .any(|s| matches!(s.source, Source::SnowEstimates(_)))
    }

    /// Whether the range reaches the still-filling bucket, so the answer changes with every
    /// reading.
    pub fn reaches_tail(&self) -> bool {
        self.window.to > self.tail_start
    }
}

fn keeps_mean(key: MetricKey, level: BucketLevel) -> bool {
    METRICS
        .iter()
        .find(|m| m.key == key)
        .is_some_and(|m| kept(m, level).contains(&Strategy::Mean))
}

/// The aggregates `level` keeps for `m`, in catalogue order.
fn kept(m: &MetricMeta, level: BucketLevel) -> Vec<Strategy> {
    let columns = LEVELS
        .iter()
        .find(|l| l.name == level.as_str())
        .map_or(&[][..], |l| l.columns);
    AGGREGATES
        .into_iter()
        .filter(|s| {
            columns
                .iter()
                .any(|c| c.metric == m.key && c.strategy == *s)
        })
        .collect()
}

fn narrowed(kept: Vec<Strategy>, only: Option<&[Strategy]>) -> Vec<Strategy> {
    match only {
        Some(only) => kept.into_iter().filter(|s| only.contains(s)).collect(),
        None => kept,
    }
}

/// The columns for the metrics asked for, each with its aggregates.
fn series_for(
    keys: &[&'static str],
    only: Option<&[Strategy]>,
    level: BucketLevel,
) -> Result<Vec<SeriesPlan>, ApiError> {
    let mut out = Vec::with_capacity(keys.len());
    for key in keys {
        let source = source(key)?.ok_or_else(|| bad(format!("{key} has no history.")))?;
        let all = aggregates_of(source, level);
        if all.is_empty() {
            return Err(bad(format!("{key} has no history.")));
        }
        let aggregates = narrowed(all.clone(), only);
        if aggregates.is_empty() {
            let names: Vec<&str> = all.into_iter().map(aggregate_name).collect();
            return Err(bad(format!(
                "{key} keeps no such aggregate. Use one of: {}.",
                names.join(", ")
            )));
        }
        out.push(SeriesPlan {
            key,
            source,
            aggregates,
        });
    }
    Ok(out)
}

/// A stored metric's kept aggregates; a derived one's history is its mean.
fn aggregates_of(source: Source, level: BucketLevel) -> Vec<Strategy> {
    match source {
        Source::Stored(m) => kept(m, level),
        Source::Means(..) | Source::SnowEstimates(_) => vec![Strategy::Mean],
    }
}

/// The window and columns for `req`. Without `metrics`, every metric with a history at
/// the window's level; [`read`] then leaves out those with no value in the window, so the
/// answer does not depend on what the station's newest reading happens to hold.
pub fn plan(
    h: &Handlers,
    station: &StationView,
    req: &Request,
    now: DateTime<Utc>,
) -> Result<Plan, ApiError> {
    let (from, to) = req.bounds(now)?;
    let window = window(from, to, req.step, now)?;
    let only = req.aggregates.as_deref();
    let series = match &req.metrics {
        Some(keys) => series_for(keys, only, window.level)?,
        None => every_series(window.level, only, h.directory.is_snow_station(station)),
    };
    Ok(Plan {
        station: station.id,
        key: station.key.clone(),
        window,
        tail_start: floor(now, width(window.level)).unwrap_or(now),
        only_recorded: req.metrics.is_none(),
        series,
    })
}

/// Every metric with a history at `level`, stored then derived, in field order. The
/// dip-erased depth only for a snow station, the one kind that stores it.
fn every_series(level: BucketLevel, only: Option<&[Strategy]>, snow: bool) -> Vec<SeriesPlan> {
    let stored = METRICS.iter().map(|m| (m.field_number, m.name));
    let derived = DERIVED
        .iter()
        .filter(|d| snow || d.name != SNOW_ESTIMATES)
        .map(|d| (d.field_number, d.name));
    let mut keys: Vec<(u32, &'static str)> = stored.chain(derived).collect();
    keys.sort_unstable();
    keys.into_iter()
        .filter_map(|(_, key)| {
            let source = source(key).ok().flatten()?;
            let aggregates = narrowed(aggregates_of(source, level), only);
            (!aggregates.is_empty()).then_some(SeriesPlan {
                key,
                source,
                aggregates,
            })
        })
        .collect()
}

/// One metric's columns, `None` for an empty bucket. Only the aggregates the metric keeps
/// are present.
#[derive(Debug, Clone, Default, PartialEq, Serialize, utoipa::ToSchema)]
#[schema(
    description = "One metric's columns, one per summary it keeps, each as long as `time`; null \
                        for a step with no readings."
)]
pub struct Series {
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "column")]
    /// The mean of each step.
    #[schema(value_type = Vec<Option<f64>>)]
    pub mean: Option<Vec<Option<f64>>>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "column")]
    /// The lowest value in each step.
    #[schema(value_type = Vec<Option<f64>>)]
    pub min: Option<Vec<Option<f64>>>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "column")]
    /// The highest value in each step.
    #[schema(value_type = Vec<Option<f64>>)]
    pub max: Option<Vec<Option<f64>>>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "column")]
    /// The sum over each step, such as rain fallen.
    #[schema(value_type = Vec<Option<f64>>)]
    pub total: Option<Vec<Option<f64>>>,
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "column")]
    /// The mean direction over each step, for wind direction.
    #[schema(value_type = Vec<Option<f64>>)]
    pub circular_mean: Option<Vec<Option<f64>>>,
}

impl Series {
    /// Whether no column holds a value.
    fn is_empty(&self) -> bool {
        [
            &self.mean,
            &self.min,
            &self.max,
            &self.total,
            &self.circular_mean,
        ]
        .into_iter()
        .flatten()
        .flatten()
        .all(Option::is_none)
    }

    fn slot(&mut self, s: Strategy) -> &mut Option<Vec<Option<f64>>> {
        match s {
            Strategy::Mean => &mut self.mean,
            Strategy::Min => &mut self.min,
            Strategy::Max => &mut self.max,
            Strategy::Total => &mut self.total,
            Strategy::CircularMean => &mut self.circular_mean,
        }
    }
}

fn column<S: Serializer>(v: &Option<Vec<Option<f64>>>, s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let values = v.as_deref().unwrap_or(&[]);
    let mut seq = s.serialize_seq(Some(values.len()))?;
    for v in values {
        seq.serialize_element(&Num(*v))?;
    }
    seq.end()
}

struct Num(Option<f64>);

impl Serialize for Num {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Some(v) => number(v, s),
            None => s.serialize_none(),
        }
    }
}

fn times<S: Serializer>(v: &[DateTime<Utc>], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(v.iter().map(|t| rfc3339(*t)))
}

fn instant<S: Serializer>(t: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&rfc3339(*t))
}

/// A history as served.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct History {
    /// The station's id.
    pub station: i64,
    /// The first point's start, on the step's grid.
    #[serde(serialize_with = "instant")]
    pub from: DateTime<Utc>,
    /// The end, not included.
    #[serde(serialize_with = "instant")]
    pub to: DateTime<Utc>,
    /// The time between points, such as `5m`, `1h` or `1d`.
    #[schema(value_type = String, pattern = "^[0-9]+[mhd]$")]
    pub step: Step,
    /// Each metric's unit code, keyed as `series` is.
    #[schema(value_type = BTreeMap<String, String>)]
    pub units: BTreeMap<&'static str, &'static str>,
    /// Each point's start, oldest first. Every column in `series` has this length.
    #[serde(serialize_with = "times")]
    pub time: Vec<DateTime<Utc>>,
    /// By metric name.
    #[schema(value_type = BTreeMap<String, Series>)]
    pub series: BTreeMap<&'static str, Series>,
}

/// Read `plan`'s buckets, merge them into steps, finish them and convert them to `choice`.
pub async fn read(h: &Handlers, plan: &Plan, choice: &UnitChoice) -> Result<History, ApiError> {
    let store = h
        .reading_store()
        .ok_or_else(|| ApiError::Unavailable(UNAVAILABLE.into()))?;
    let columns = plan.columns();
    let (prefix, rest) = if columns.is_empty() {
        (Arc::default(), Range::default())
    } else {
        fetch(h, store.as_ref(), plan, &columns).await?
    };
    let buckets = prefix
        .iter()
        .chain(&rest.prefix)
        .chain(&rest.backfill)
        .chain(&rest.tail);
    let merged: Vec<Vec<Option<f64>>> = merge(buckets, &plan.window, columns.len())
        .into_iter()
        .map(|col| {
            col.into_iter()
                .map(|p| p.and_then(Partial::finish))
                .collect()
        })
        .collect();
    let column = |c: SpanColumn| columns.iter().position(|x| *x == c).map(|i| &merged[i]);
    let estimates = if plan.reads_estimates() {
        estimates(h, plan).await
    } else {
        Vec::new()
    };

    let mut units = BTreeMap::new();
    let mut series = BTreeMap::new();
    for s in &plan.series {
        let mut out = Series::default();
        match s.source {
            Source::Stored(m) => {
                let stored = Unit::from_code(m.unit);
                units.insert(
                    m.name,
                    stored.map_or(m.unit, |u| choice.target(u, m.quantity).code()),
                );
                for a in &s.aggregates {
                    let values = column((m.key, Agg::of_strategy(*a)))
                        .map(|col| {
                            col.iter()
                                .map(|v| {
                                    let v = (*v)?;
                                    Some(match stored {
                                        Some(u) => choice.convert(u, m.quantity, m.decimals, v).1,
                                        None => v,
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    *out.slot(*a) = Some(values);
                }
            }
            Source::Means(d, _) => {
                units.insert(d.name, choice.target(d.unit, d.quantity).code());
                let values = (0..plan.window.points)
                    .map(|i| {
                        let mean = |k: MetricKey| column((k, Agg::Mean)).and_then(|col| col[i]);
                        let v = from_means(d.name, mean)?;
                        Some(choice.convert(d.unit, d.quantity, d.decimals, v).1)
                    })
                    .collect();
                out.mean = Some(values);
            }
            Source::SnowEstimates(d) => {
                units.insert(d.name, choice.target(d.unit, d.quantity).code());
                out.mean = Some(
                    estimate_steps(&estimates, &plan.window)
                        .into_iter()
                        .map(|v| v.map(|mm| choice.convert(d.unit, d.quantity, d.decimals, mm).1))
                        .collect(),
                );
            }
        }
        if plan.only_recorded && out.is_empty() {
            units.remove(s.key);
            continue;
        }
        series.insert(s.key, out);
    }
    Ok(History {
        station: plan.station,
        from: plan.window.from,
        to: plan.window.to,
        step: plan.window.step,
        units,
        time: plan.window.times(),
        series,
    })
}

/// The gauge's dip-erased depths over the window, at their own cadence or the table's,
/// whichever is wider. None when the snow cache cannot be read, which is logged: the
/// rest of the history is still served.
async fn estimates(h: &Handlers, plan: &Plan) -> Vec<DepthEstimate> {
    let Some(cache) = h.snow.load() else {
        tracing::warn!(station = %plan.key, "the snow cache is unavailable, so the history has no dip-erased depth");
        return Vec::new();
    };
    let w = &plan.window;
    let width = width(w.level).max(ESTIMATE_WIDTH);
    let (Some(from), Ok(std_width)) = (floor(w.from, width), width.to_std()) else {
        return Vec::new();
    };
    match cache
        .estimate_series(&plan.key, from, w.to, std_width)
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!(
                station = %plan.key,
                err = %mw_types::DisplayChain(&e),
                "the snow depth estimates could not be read, so the history has none"
            );
            Vec::new()
        }
    }
}

/// Each step's dip-erased depth in millimetres: the mean of the estimates that start in it,
/// or for a step finer than the estimates, the estimate it falls in.
fn estimate_steps(rows: &[DepthEstimate], w: &Window) -> Vec<Option<f64>> {
    const MM_PER_INCH: f64 = 25.4;
    let step = w.step.duration();
    let width = width(w.level).max(ESTIMATE_WIDTH);
    w.times()
        .into_iter()
        .map(|t| {
            let within: Vec<f64> = rows
                .iter()
                .filter(|r| r.bucket >= t && r.bucket < t + step)
                .map(|r| f64::from(r.depth_in))
                .collect();
            let inches = if within.is_empty() {
                let start = floor(t, width)?;
                (step < width)
                    .then(|| rows.iter().find(|r| r.bucket == start))
                    .flatten()
                    .map(|r| f64::from(r.depth_in))
            } else {
                Some(within.iter().sum::<f64>() / within.len() as f64)
            }?;
            Some(inches * MM_PER_INCH)
        })
        .collect()
}

/// Every level bucket in the window, oldest first, in two parts: the materialised prefix,
/// from the cache when it holds this range, and what the store returned after it. A
/// complete prefix is cached; the tail never is.
async fn fetch(
    h: &Handlers,
    store: &dyn ReadingStore,
    plan: &Plan,
    columns: &[SpanColumn],
) -> Result<(Arc<Vec<RangeBucket>>, Range), ApiError> {
    let w = &plan.window;
    let key = Key {
        station: plan.key.clone(),
        level: w.level,
        from: w.from,
        prefix_end: w.to.min(plan.tail_start),
        columns: columns.to_vec(),
    };
    let cached = h.history_cache.get(&key);
    let start = if cached.is_some() {
        key.prefix_end
    } else {
        w.from
    };

    // A day-level range can hold more buckets than one store query returns.
    let chunk = width(w.level) * STORE_ROWS as i32;
    let mut answer = Range::default();
    let mut at = start;
    while at < w.to {
        let until = at.checked_add_signed(chunk).map_or(w.to, |u| u.min(w.to));
        let q = RangeQuery {
            station: plan.key.clone(),
            level: w.level,
            from: at,
            until,
            tail_start: plan.tail_start,
            columns: columns.to_vec(),
            limit: ((until - at).num_seconds() / width(w.level).num_seconds()) as usize,
        };
        let part = store.range(q).await.map_err(|e| {
            tracing::warn!(
                station = %plan.key,
                err = %mw_types::DisplayChain(&e),
                "the history query failed"
            );
            ApiError::Unavailable(UNAVAILABLE.into())
        })?;
        answer.prefix.extend(part.prefix);
        answer.backfill.extend(part.backfill);
        if part.tail.is_some() {
            answer.tail = part.tail;
        }
        at = until;
    }

    let prefix = match cached {
        Some(prefix) => prefix,
        None => {
            let prefix = Arc::new(std::mem::take(&mut answer.prefix));
            if answer.backfill.is_empty() {
                h.history_cache.put(key, Arc::clone(&prefix));
            }
            prefix
        }
    };
    Ok((prefix, answer))
}

/// Level buckets merged into the window's steps: one list per column, one slot per point,
/// `None` where no bucket in the step carried the column.
fn merge<'a>(
    buckets: impl Iterator<Item = &'a RangeBucket>,
    w: &Window,
    columns: usize,
) -> Vec<Vec<Option<Partial>>> {
    let mut out = vec![vec![None; w.points]; columns];
    let step = w.step.duration().num_seconds();
    for b in buckets {
        let offset = (b.bucket - w.from).num_seconds();
        if offset < 0 || b.bucket >= w.to {
            continue;
        }
        let i = (offset / step) as usize;
        for (slots, v) in out.iter_mut().zip(&b.values) {
            let Some(v) = *v else { continue };
            slots[i] = match slots[i] {
                None => Some(v),
                Some(acc) => acc.merge(v),
            };
        }
    }
    out
}

/// How long a cache may keep a history: revalidated while the range still reaches now, a
/// minute once it is past.
pub fn cache(plan: &Plan) -> &'static str {
    if plan.reaches_tail() {
        "no-cache"
    } else {
        reply::MINUTE
    }
}

pub async fn handle(ask: &Ask<'_>, raw: &str) -> Result<Response<Body>, ApiError> {
    let station = ask.h.station(ask.website, raw)?;
    let choice = params::units(&ask.query, ask.website.units)?;
    let req = Request::parse(&ask.query)?;
    let plan = plan(ask.h, station, &req, Utc::now())?;
    let body = read(ask.h, &plan, &choice).await?;
    let cache = cache(&plan);
    let mut tag = Tag::new();
    tag.add(ask.website.id.get()).add(choice.key());
    Ok(reply::json(&body, cache, tag, ask.headers))
}

fn bad(summary: String) -> ApiError {
    ApiError::BadRequest(summary)
}

fn too_many_points() -> ApiError {
    bad("That is more than 10,000 points. Use a larger step or a shorter range.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        "2026-12-14T17:05:30Z".parse().expect("an instant")
    }
    fn m(n: i64) -> Duration {
        Duration::minutes(n)
    }
    fn h(n: i64) -> Duration {
        Duration::hours(n)
    }
    fn d(n: i64) -> Duration {
        Duration::days(n)
    }
    fn recent(span: Duration) -> BucketLevel {
        choose(span, now() - span, now())
    }
    fn plan_err(span: Duration, from: DateTime<Utc>, step: Option<Duration>) -> String {
        window(from, from + span, step, now())
            .expect_err("refused")
            .summary()
            .to_owned()
    }
    fn at(s: &str) -> DateTime<Utc> {
        s.parse().expect("an instant")
    }

    #[test]
    fn the_table_is_chosen_by_range_length_like_span() {
        assert_eq!(recent(h(6)), BucketLevel::Minute);
        assert_eq!(recent(h(7)), BucketLevel::FiveMinute);
        assert_eq!(recent(d(2)), BucketLevel::FiveMinute);
        assert_eq!(recent(d(14)), BucketLevel::Hour);
        assert_eq!(recent(d(15)), BucketLevel::Day);
    }

    #[test]
    fn a_range_older_than_its_tables_retention_moves_to_the_next_coarser_table() {
        assert_eq!(choose(h(3), now() - d(10), now()), BucketLevel::FiveMinute);
        assert_eq!(choose(h(3), now() - d(30), now()), BucketLevel::Hour);
        assert_eq!(choose(h(3), now() - d(365), now()), BucketLevel::Day);
    }

    #[test]
    fn the_retention_table_matches_the_migration() {
        let sql = include_str!(
            "../../../migrations/20261102042200_reassert_aggregate_indexes_and_policies.sql"
        );
        for (level, days) in RETENTION_DAYS {
            let view = LEVELS
                .iter()
                .find(|l| l.name == level.as_str())
                .expect("a level")
                .view;
            let policy = format!("add_retention_policy('{view}', drop_after => INTERVAL '");
            let found = sql.find(&policy).map(|i| {
                let rest = &sql[i + policy.len()..];
                rest[..rest.find(" days").expect("days")].to_owned()
            });
            assert_eq!(found, days.map(|d| d.to_string()), "{view}");
        }
    }

    #[test]
    fn a_step_is_a_whole_multiple_of_the_tables_bucket() {
        assert_eq!(step(m(15), BucketLevel::FiveMinute), Ok(3));
        assert_eq!(step(d(7), BucketLevel::Day), Ok(7));
        assert_eq!(
            step(m(7), BucketLevel::FiveMinute).unwrap_err().to_string(),
            "This range is read from 5-minute readings. Use a step that is a whole number of \
             5-minute steps, such as step=5m or step=15m."
        );
        assert!(step(m(1), BucketLevel::FiveMinute).is_err());
    }

    #[test]
    fn a_finer_step_than_the_table_names_the_finest_that_works() {
        assert_eq!(
            plan_err(h(3), now() - d(30), Some(m(1))),
            "1-minute readings are kept for 7 days. Use step=1h for this range."
        );
        assert_eq!(
            plan_err(h(3), now() - d(30), Some(m(15))),
            "5-minute readings are kept for 14 days. Use step=1h for this range."
        );
        assert_eq!(
            plan_err(h(3), now() - d(365), Some(h(6))),
            "1-hour readings are kept for 90 days. Use step=1d for this range."
        );
    }

    #[test]
    fn the_step_is_reported_in_its_largest_whole_unit() {
        assert_eq!(Step::of(m(15)).to_string(), "15m");
        assert_eq!(Step::of(h(1)).to_string(), "1h");
        assert_eq!(Step::of(m(90)).to_string(), "90m");
        assert_eq!(Step::of(h(25)).to_string(), "25h");
        assert_eq!(Step::of(d(7)).to_string(), "7d");
        assert_eq!(Step::of(d(7)).duration(), d(7));
    }

    #[test]
    fn from_is_included_and_to_is_not() {
        let w = window(
            at("2026-12-13T00:00:00Z"),
            at("2026-12-14T00:00:00Z"),
            Some(h(1)),
            now(),
        )
        .expect("a window");
        assert_eq!(
            (w.level, w.per_step, w.points),
            (BucketLevel::FiveMinute, 12, 24)
        );
        let t = w.times();
        assert_eq!(t.first(), Some(&at("2026-12-13T00:00:00Z")));
        assert_eq!(t.last(), Some(&at("2026-12-13T23:00:00Z")));
    }

    #[test]
    fn the_range_is_aligned_out_to_the_step_grid() {
        let w = window(
            at("2026-12-14T10:07:00Z"),
            at("2026-12-14T11:52:30Z"),
            Some(m(15)),
            now(),
        )
        .expect("a window");
        assert_eq!(w.from, at("2026-12-14T10:00:00Z"));
        assert_eq!(w.to, at("2026-12-14T12:00:00Z"));
        assert_eq!(
            (w.level, w.per_step, w.points),
            (BucketLevel::Minute, 15, 8)
        );
    }

    #[test]
    fn too_many_points_is_refused() {
        let w = window(now() - h(6), now(), Some(m(1)), now()).expect("360 points");
        assert_eq!(w.points, 361, "aligned out to whole minutes at both ends");
        assert_eq!(
            plan_err(d(365 * 40), now() - d(365 * 40), Some(d(1))),
            "That is more than 10,000 points. Use a larger step or a shorter range."
        );
        assert!(window(now() - d(365 * 40), now(), Some(d(7)), now()).is_ok());
    }

    #[test]
    fn an_absurd_step_or_range_is_refused_rather_than_overflowing() {
        assert_eq!(
            plan_err(d(30), now() - d(30), Some(d(99_999_999))),
            "That step is too large."
        );
        let r = Request {
            range: Some(d(99_999_999_999)),
            ..Request::default()
        };
        assert_eq!(
            r.bounds(now()).unwrap_err().summary(),
            "That range is too long."
        );
    }

    #[test]
    fn bounds_default_to_the_last_day_and_take_range_or_from() {
        let r = Request::default();
        assert_eq!(r.bounds(now()), Ok((now() - h(24), now())));
        let r = Request {
            range: Some(d(7)),
            to: Some(at("2026-12-10T00:00:00Z")),
            ..Request::default()
        };
        assert_eq!(
            r.bounds(now()),
            Ok((at("2026-12-03T00:00:00Z"), at("2026-12-10T00:00:00Z")))
        );
        let both = Request {
            range: Some(d(7)),
            from: Some(now() - d(1)),
            ..Request::default()
        };
        assert_eq!(
            both.bounds(now()).unwrap_err().summary(),
            "Use from or range, not both."
        );
        let backwards = Request {
            from: Some(now()),
            to: Some(now() - h(1)),
            ..Request::default()
        };
        assert_eq!(
            backwards.bounds(now()).unwrap_err().summary(),
            "from must be before to."
        );
    }

    #[test]
    fn columns_are_the_aggregates_each_metric_keeps() {
        let s = series_for(
            &["out_temp", "wind_dir", "rain_incremental"],
            None,
            BucketLevel::Hour,
        )
        .expect("columns");
        let got: Vec<(&str, Vec<&str>)> = s
            .iter()
            .map(|s| {
                (
                    s.key,
                    s.aggregates.iter().map(|a| aggregate_name(*a)).collect(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ("out_temp", vec!["mean", "min", "max"]),
                ("wind_dir", vec!["circular_mean"]),
                ("rain_incremental", vec!["total"]),
            ]
        );
        let only =
            series_for(&["out_temp"], Some(&[Strategy::Max]), BucketLevel::Day).expect("columns");
        assert_eq!(only[0].aggregates, vec![Strategy::Max]);
    }

    #[test]
    fn a_metric_without_history_is_refused() {
        let err = |k: &'static str, only: Option<&[Strategy]>| {
            series_for(&[k], only, BucketLevel::Minute)
                .unwrap_err()
                .summary()
                .to_owned()
        };
        assert_eq!(err("rain_24h", None), "rain_24h has no history.");
        assert_eq!(
            err("dew_point", Some(&[Strategy::Max])),
            "dew_point keeps no such aggregate. Use one of: mean."
        );
        assert_eq!(err("extra_text1", None), "extra_text1 has no history.");
        assert_eq!(
            err("rain_incremental", Some(&[Strategy::Mean])),
            "rain_incremental keeps no such aggregate. Use one of: total."
        );
    }

    #[test]
    fn a_to_near_the_earliest_instant_is_refused_rather_than_overflowing() {
        let req = Request {
            to: Some(DateTime::<Utc>::MIN_UTC),
            ..Default::default()
        };
        assert!(req.bounds(now()).is_err());
    }

    /// `METRICS` in the station page's `web/src/lib/charts.ts`: one key without a history
    /// would fail that station's whole chart request.
    #[test]
    fn every_metric_the_station_page_charts_has_a_history_at_every_level() {
        let page = [
            "out_temp",
            "feels_like",
            "dew_point",
            "out_humidity",
            "barometer",
            "wind_speed",
            "wind_dir",
            "rain_incremental",
            "solar_watts",
            "potential_solar_watts",
            "station_battery_voltage",
            "snow_depth",
            "snow_depth_corrected",
            "pm25",
            "extra_float2",
            "extra_float3",
            "extra_float4",
            "co2",
        ];
        for level in [
            BucketLevel::Minute,
            BucketLevel::FiveMinute,
            BucketLevel::Hour,
            BucketLevel::Day,
        ] {
            if let Err(e) = series_for(&page, None, level) {
                panic!("{level:?}: {e:?}");
            }
        }
    }

    #[test]
    fn a_derived_metric_reads_its_inputs_means_each_once() {
        let s = series_for(
            &["out_temp", "dew_point", "feels_like"],
            Some(&[Strategy::Mean]),
            BucketLevel::Hour,
        )
        .expect("columns");
        let plan = Plan {
            station: 2,
            key: StationKey::new("backyard"),
            window: window(
                at("2026-12-14T00:00:00Z"),
                at("2026-12-14T03:00:00Z"),
                None,
                now(),
            )
            .expect("a window"),
            tail_start: now(),
            only_recorded: false,
            series: s,
        };
        assert_eq!(
            plan.columns(),
            vec![
                (MetricKey::OutTemp, Agg::Mean),
                (MetricKey::OutHumidity, Agg::Mean),
                (MetricKey::WindSpeed, Agg::Mean),
            ]
        );
        assert!(!plan.reads_estimates());
        assert!(derived_has_history("snow_depth_corrected"));
        assert!(derived_has_history("aqi_pm25"));
        assert!(!derived_has_history("snow_24h"));
    }

    #[test]
    fn estimates_are_averaged_per_step_and_spread_over_finer_steps() {
        let est = |minute: i64, depth_in: f32| DepthEstimate {
            bucket: at("2026-12-14T00:00:00Z") + m(minute),
            depth_in,
        };
        let rows = [est(0, 1.0), est(5, 2.0), est(10, 3.0)];
        let quarter = window(
            at("2026-12-14T00:00:00Z"),
            at("2026-12-14T00:30:00Z"),
            Some(m(15)),
            now(),
        )
        .expect("a window");
        assert_eq!(
            estimate_steps(&rows, &quarter),
            vec![Some(2.0 * 25.4), None]
        );
        let minutes = Window {
            level: BucketLevel::Minute,
            step: Step::of(m(1)),
            per_step: 1,
            points: 7,
            ..quarter
        };
        let got = estimate_steps(&rows, &minutes);
        assert_eq!(got[0], Some(25.4));
        assert_eq!(got[4], Some(25.4), "minute 4 is in the bucket from 0");
        assert_eq!(got[5], Some(2.0 * 25.4));
    }

    #[test]
    fn merged_buckets_are_aligned_to_the_step_grid_and_empty_ones_are_null() {
        let w = window(
            at("2026-12-14T00:00:00Z"),
            at("2026-12-14T00:45:00Z"),
            Some(m(15)),
            now(),
        )
        .expect("a window");
        let bucket = |minute: i64, sum: f64, max: f64| RangeBucket {
            bucket: at("2026-12-14T00:00:00Z") + m(minute),
            values: vec![
                Some(Partial::Mean { sum, count: 1.0 }),
                Some(Partial::Max(max)),
            ],
        };
        let buckets = [
            bucket(0, 10.0, 10.0),
            bucket(5, 20.0, 25.0),
            bucket(40, 4.0, 4.0),
            bucket(45, 99.0, 99.0),
        ];
        let merged = merge(buckets.iter(), &w, 2);
        let finished: Vec<Vec<Option<f64>>> = merged
            .into_iter()
            .map(|c| c.into_iter().map(|p| p.and_then(Partial::finish)).collect())
            .collect();
        assert_eq!(
            finished,
            vec![
                vec![Some(15.0), None, Some(4.0)],
                vec![Some(25.0), None, Some(4.0)],
            ]
        );
    }

    mod router {
        use super::*;
        use crate::config::WebsiteView;
        use crate::testing::{get, reading, site, station, Db, World};
        use axum::http::{header, StatusCode};
        use mw_types::MetricKey;
        use serde_json::json;

        fn minute(t: DateTime<Utc>) -> DateTime<Utc> {
            floor(t, Duration::minutes(1)).expect("in range")
        }

        fn temp(t: DateTime<Utc>, mean_f: f64) -> RangeBucket {
            RangeBucket {
                bucket: t,
                values: vec![
                    Some(Partial::Mean {
                        sum: mean_f * 2.0,
                        count: 2.0,
                    }),
                    Some(Partial::Min(mean_f - 1.0)),
                    Some(Partial::Max(mean_f + 1.0)),
                ],
            }
        }

        fn world(buckets: Vec<RangeBucket>) -> World {
            let mut db = Db::default();
            db.history.insert(StationKey::new("backyard"), buckets);
            World {
                websites: vec![WebsiteView {
                    primary_station: Some(StationKey::new("backyard")),
                    ..site(1, "backyard.test")
                }],
                stations: vec![station(2, "backyard", Some((39.7, -105.0)))],
                snapshots: vec![(StationKey::new("backyard"), {
                    let mut r = reading("backyard", 1);
                    r.out_temp = Some(50.0);
                    r.extra_text1 = Some("hello".into());
                    r
                })],
                db: Some(db),
            }
        }

        type Asked = Arc<std::sync::Mutex<Vec<RangeQuery>>>;

        fn handlers(w: World) -> (Arc<Handlers>, Asked) {
            let asked =
                w.db.as_ref()
                    .map(|d| Arc::clone(&d.ranges))
                    .unwrap_or_default();
            (w.handlers(), asked)
        }

        fn asked(a: &Asked) -> Vec<RangeQuery> {
            a.lock().expect("not poisoned").clone()
        }

        #[tokio::test]
        async fn three_hours_to_now_reads_minutes_and_ends_with_the_tail() {
            let tail = minute(Utc::now());
            let (h, a) = handlers(world(vec![
                temp(tail - Duration::minutes(10), 68.0),
                temp(tail, 50.0),
            ]));
            let (status, headers, body) = get(
                &h,
                "backyard.test",
                "/data/v2/stations/2/history?range=3h&metrics=out_temp&units=metric",
                &[],
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
            let q = asked(&a);
            assert_eq!(q[0].level, BucketLevel::Minute);
            assert_eq!(
                q[0].columns,
                vec![
                    (MetricKey::OutTemp, Agg::Mean),
                    (MetricKey::OutTemp, Agg::Min),
                    (MetricKey::OutTemp, Agg::Max)
                ]
            );
            assert_eq!(body["step"], json!("1m"));
            assert_eq!(body["units"], json!({"out_temp": "degC"}));
            let time = body["time"].as_array().expect("times");
            let mean = body["series"]["out_temp"]["mean"]
                .as_array()
                .expect("means");
            assert_eq!(time.len(), mean.len());
            assert!(mean.contains(&json!(10)), "the still-filling bucket, 50 °F");
            assert!(mean.contains(&json!(20)), "68 °F ten minutes ago");
            assert!(mean.contains(&json!(null)));
            assert!(body["series"]["out_temp"].get("total").is_none());
        }

        #[tokio::test]
        async fn three_hours_a_month_ago_reads_hours_and_is_cacheable() {
            let to = minute(Utc::now()) - Duration::days(30);
            let path = format!(
                "/data/v2/stations/2/history?from={}&to={}&metrics=out_temp",
                rfc3339(to - Duration::hours(3)),
                rfc3339(to)
            );
            let (h, a) = handlers(world(Vec::new()));
            let (status, headers, body) = get(&h, "backyard.test", &path, &[]).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=60");
            assert_eq!(asked(&a)[0].level, BucketLevel::Hour);
            assert_eq!(body["step"], json!("1h"));

            let path = format!("{path}&step=1m");
            let (status, _, body) = get(&h, "backyard.test", &path, &[]).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(
                body["summary"],
                json!("1-minute readings are kept for 7 days. Use step=1h for this range.")
            );
        }

        #[tokio::test]
        async fn a_second_request_within_the_ttl_asks_only_for_the_tail() {
            for _ in 0..3 {
                let before = minute(Utc::now());
                let (h, a) = handlers(world(vec![temp(before - Duration::minutes(10), 68.0)]));
                let path = "/data/v2/stations/2/history?range=3h&metrics=out_temp";
                let (_, _, first) = get(&h, "backyard.test", path, &[]).await;
                let (_, _, second) = get(&h, "backyard.test", path, &[]).await;
                if minute(Utc::now()) != before {
                    continue;
                }
                let q = asked(&a);
                assert_eq!(q.len(), 2);
                assert_eq!(q[0].from, before - Duration::hours(3));
                assert_eq!(q[1].from, before, "only the still-filling bucket");
                assert_eq!(first, second);
                return;
            }
            panic!("every attempt crossed a minute boundary");
        }

        #[tokio::test]
        async fn without_metrics_every_metric_with_a_recorded_history_is_served() {
            let tail = minute(Utc::now());
            let mut db = Db::default();
            db.columns.insert(
                StationKey::new("backyard"),
                vec![keyed_temp(tail - Duration::hours(1), 50.0)],
            );
            let h = World {
                db: Some(db),
                ..world(Vec::new())
            }
            .handlers();
            let (status, _, body) =
                get(&h, "backyard.test", "/data/v2/stations/2/history", &[]).await;
            assert_eq!(status, StatusCode::OK);
            let series = body["series"].as_object().expect("series");
            assert_eq!(
                series.keys().collect::<Vec<_>>(),
                vec!["feels_like", "out_temp"]
            );
            assert!(series["feels_like"].get("min").is_none());
            assert_eq!(body["step"], json!("5m"));
            assert_eq!(body["time"].as_array().map(Vec::len), Some(289));
        }

        /// A bucket holding only `out_temp`'s mean, min and max, for the column-keyed fake.
        fn keyed_temp(t: DateTime<Utc>, mean_f: f64) -> crate::testing::KeyedBucket {
            (
                t,
                vec![
                    (
                        (MetricKey::OutTemp, Agg::Mean),
                        Partial::Mean {
                            sum: mean_f,
                            count: 1.0,
                        },
                    ),
                    ((MetricKey::OutTemp, Agg::Min), Partial::Min(mean_f - 1.0)),
                    ((MetricKey::OutTemp, Agg::Max), Partial::Max(mean_f + 1.0)),
                ],
            )
        }

        #[tokio::test]
        async fn an_offline_station_without_metrics_still_gets_its_stored_history() {
            let tail = minute(Utc::now());
            let mut db = Db::default();
            db.columns.insert(
                StationKey::new("backyard"),
                vec![
                    keyed_temp(tail - Duration::hours(3), 41.0),
                    keyed_temp(tail - Duration::hours(2), 50.0),
                ],
            );
            let w = World {
                snapshots: vec![],
                db: Some(db),
                ..world(Vec::new())
            };
            let (status, _, body) = get(
                &w.handlers(),
                "backyard.test",
                "/data/v2/stations/2/history?units=metric",
                &[],
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let series = body["series"].as_object().expect("series");
            let mean = series["out_temp"]["mean"].as_array().expect("means");
            assert!(mean.contains(&json!(5)), "41 °F three hours ago: {mean:?}");
            assert!(mean.contains(&json!(10)), "50 °F two hours ago: {mean:?}");
            assert!(
                series
                    .keys()
                    .all(|k| *k == "out_temp" || *k == "feels_like"),
                "metrics with no values in the window are left out: {:?}",
                series.keys().collect::<Vec<_>>()
            );
        }

        #[tokio::test]
        async fn a_metric_missing_from_the_newest_reading_keeps_its_history() {
            let tail = minute(Utc::now());
            let mut db = Db::default();
            db.columns.insert(
                StationKey::new("backyard"),
                vec![(
                    tail - Duration::hours(2),
                    vec![(
                        (MetricKey::OutHumidity, Agg::Mean),
                        Partial::Mean {
                            sum: 40.0,
                            count: 1.0,
                        },
                    )],
                )],
            );
            let w = World {
                db: Some(db),
                ..world(Vec::new())
            };
            let (status, _, body) = get(
                &w.handlers(),
                "backyard.test",
                "/data/v2/stations/2/history",
                &[],
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let mean = body["series"]["out_humidity"]["mean"]
                .as_array()
                .expect("out_humidity is served though the newest reading lacks it");
            assert!(mean.contains(&json!(40)), "{mean:?}");
        }

        #[tokio::test]
        async fn a_range_near_the_latest_instant_is_read_without_overflowing() {
            let h = world(Vec::new()).handlers();
            let req = Request {
                from: Some(at("+262100-01-01T00:00:00Z")),
                to: Some(at("+262142-01-01T00:00:00Z")),
                step: Some(Duration::days(7)),
                metrics: Some(vec!["out_temp"]),
                ..Default::default()
            };
            let station = h.directory.stations()[0].clone();
            let plan = plan(&h, &station, &req, Utc::now()).expect("a plan");
            let choice = UnitChoice::from_preset(mw_types::units::Preset::Us);
            let history = read(&h, &plan, &choice).await.expect("a history");
            assert!(history.series["out_temp"]
                .mean
                .as_ref()
                .is_some_and(|m| m.iter().all(Option::is_none)));
        }

        #[tokio::test]
        async fn dew_point_is_computed_from_each_steps_means() {
            let tail = minute(Utc::now());
            let mean = |v: f64| Some(Partial::Mean { sum: v, count: 1.0 });
            let (h, a) = handlers(world(vec![RangeBucket {
                bucket: tail - Duration::minutes(10),
                values: vec![mean(68.0), mean(50.0)],
            }]));
            let (status, _, body) = get(
                &h,
                "backyard.test",
                "/data/v2/stations/2/history?range=1h&metrics=dew_point&units=metric",
                &[],
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(
                asked(&a)[0].columns,
                vec![
                    (MetricKey::OutTemp, Agg::Mean),
                    (MetricKey::OutHumidity, Agg::Mean)
                ]
            );
            assert_eq!(body["units"], json!({"dew_point": "degC"}));
            let want = mw_pipeline::derived::from_means("dew_point", |k| match k {
                MetricKey::OutTemp => Some(68.0),
                MetricKey::OutHumidity => Some(50.0),
                _ => None,
            })
            .map(|f| ((f - 32.0) * 5.0 / 9.0 * 10.0).round() / 10.0)
            .expect("both inputs");
            let means = body["series"]["dew_point"]["mean"]
                .as_array()
                .expect("means");
            assert!(means.contains(&json!(want)), "{means:?}");
            assert!(means.contains(&json!(null)));
        }

        #[tokio::test]
        async fn the_corrected_snow_depth_history_is_the_dip_erased_estimates() {
            let tail = minute(Utc::now());
            let five = tail - Duration::seconds(tail.timestamp().rem_euclid(300) + 300);
            let mut w = world(Vec::new());
            if let Some(db) = w.db.as_mut() {
                db.estimates.insert(
                    StationKey::new("backyard"),
                    vec![DepthEstimate {
                        bucket: five,
                        depth_in: 4.7,
                    }],
                );
            }
            let (h, a) = handlers(w);
            let (status, _, body) = get(
                &h,
                "backyard.test",
                "/data/v2/stations/2/history?range=1h&step=5m&metrics=snow_depth_corrected,out_temp",
                &[],
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["units"]["snow_depth_corrected"], json!("in"));
            let means = body["series"]["snow_depth_corrected"]["mean"]
                .as_array()
                .expect("means");
            assert_eq!(
                means.iter().filter(|v| **v == json!(4.7)).count(),
                1,
                "{means:?}"
            );
            assert!(
                asked(&a)[0]
                    .columns
                    .iter()
                    .all(|(k, _)| *k == MetricKey::OutTemp),
                "the estimates are not a store column"
            );
        }

        #[tokio::test]
        async fn bad_parameters_and_a_missing_store_are_reported() {
            let h = world(Vec::new()).handlers();
            for (query, status, summary) in [
                (
                    "metrics=wind_gust",
                    StatusCode::BAD_REQUEST,
                    "wind_gust has no history.",
                ),
                (
                    "range=1d&from=2026-12-01T00:00Z",
                    StatusCode::BAD_REQUEST,
                    "Use from or range, not both.",
                ),
                (
                    "range=7d&step=7m",
                    StatusCode::BAD_REQUEST,
                    "This range is read from 1-hour readings. Use a step that is a whole \
                     number of 1-hour steps, such as step=1h or step=6h.",
                ),
            ] {
                let path = format!("/data/v2/stations/2/history?{query}");
                let (got, _, body) = get(&h, "backyard.test", &path, &[]).await;
                assert_eq!((got, body["summary"].as_str()), (status, Some(summary)));
            }
            let (got, _, _) = get(&h, "backyard.test", "/data/v2/stations/9/history", &[]).await;
            assert_eq!(got, StatusCode::NOT_FOUND);

            let mut none = world(Vec::new());
            none.db = None;
            let (got, _, body) = get(
                &none.handlers(),
                "backyard.test",
                "/data/v2/stations/2/history",
                &[],
            )
            .await;
            assert_eq!(got, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(body["summary"], json!(UNAVAILABLE));
        }

        #[tokio::test]
        async fn the_etag_follows_the_units() {
            let h = world(Vec::new()).handlers();
            let path = "/data/v2/stations/2/history?range=1h&metrics=out_temp";
            let (_, us, _) = get(&h, "backyard.test", path, &[]).await;
            let (_, metric, _) =
                get(&h, "backyard.test", &format!("{path}&units=metric"), &[]).await;
            assert_ne!(us[header::ETAG], metric[header::ETAG]);
        }
    }
}
