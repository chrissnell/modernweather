//! The registry model: `metrics/registry.toml` deserialised, plus the one piece of
//! derived knowledge every emitter needs — which aggregate columns a metric expands to.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    pub schema_version: u32,
    pub defaults: Defaults,
    #[serde(default, rename = "level")]
    pub levels: Vec<Level>,
    #[serde(default, rename = "dimension")]
    pub dimensions: Vec<Dimension>,
    #[serde(default, rename = "metric")]
    pub metrics: Vec<Metric>,
    /// The closed vocabulary a metric's `unit` must name (N-7).
    #[serde(default, rename = "unit")]
    pub units: Vec<Unit>,
    /// What a client can choose a unit for, and the codes it may choose.
    #[serde(default, rename = "quantity")]
    pub quantities: Vec<Quantity>,
    /// `[[metric]]` entries with `derived = true`: computed at read time, never stored.
    /// `metrics` holds the stored ones only, so no SQL or reading type sees these.
    #[serde(skip)]
    pub derived: Vec<DerivedMetric>,
}

/// One declared unit of measure.
///
/// The whole point is that the set is closed: before this table, 25 unit strings were in
/// use with nothing checking them, so `degf` for `degF` was a valid registry edit and
/// reached the UI as a rendered label (C-W2-19). `name` is what a metric writes;
/// `label` is what a reader is shown, so the UI renders the label and never echoes the
/// internal string.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    pub name: String,
    pub label: String,
    /// Believable values for every metric in this unit, `[min, max]` inclusive. A value
    /// outside it is dropped at ingest.
    #[serde(default)]
    pub range: Option<[f64; 2]>,
    /// Why this unit's values are not range-checked. Exactly one of this and `range`.
    #[serde(default)]
    pub range_exempt: Option<String>,
    /// The request code that selects this unit for its quantity (`mm_per_hour` is `mm`).
    #[serde(default)]
    pub choice: Option<String>,
    /// The stored unit this one is converted from: `value * scale + offset`.
    #[serde(default)]
    pub converts_from: Option<String>,
    #[serde(default)]
    pub scale: Option<f64>,
    #[serde(default)]
    pub offset: Option<f64>,
    /// The v2 protobuf `Unit` enum number. Allocated once, never reused.
    #[serde(default)]
    pub number: Option<u32>,
    /// Decimal places a value in this unit is rounded to, unless its metric says otherwise.
    #[serde(default)]
    pub decimals: Option<u8>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quantity {
    pub name: String,
    pub label: String,
    pub choices: Vec<String>,
}

/// A metric the server computes from stored ones. It allocates a key and a protobuf
/// field number from the same namespace as a stored metric, and no column.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DerivedMetric {
    pub key: String,
    /// Always `true`: `Registry::parse` sorts entries on it before this is deserialised.
    #[allow(dead_code)]
    pub derived: bool,
    pub field_number: u32,
    pub label: String,
    pub unit: String,
    #[serde(default)]
    pub quantity: Option<String>,
    #[serde(default)]
    pub decimals: Option<u8>,
    pub introduced_in: String,
    #[serde(default)]
    pub deprecated: bool,
    #[serde(default)]
    pub deprecated_in: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    pub mean_representation: MeanRepr,
    pub levels: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub name: String,
    pub bucket: String,
    /// `"raw"` for the first level, otherwise the name of the level below it (D-11).
    pub source: String,
    /// Materialised-only, or real-time aggregation over the materialised data. W4's
    /// to tune; `true` is required of any level that is the source of another.
    #[serde(default = "default_true")]
    pub materialized_only: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    pub key: String,
    pub column: String,
    pub sql_type: SqlType,
    pub role: Role,
    pub field_number: u32,
    pub proto_name: String,
    pub proto_type: String,
    pub label: String,
    pub introduced_in: String,
    #[serde(default)]
    pub legacy_rest_keys: Vec<String>,
    /// Only a `metadata` dimension may be deprecated (N-14). The other three roles
    /// hold a PostgreSQL attribute number, which is never released, so retiring one
    /// is not an operation the generator can express — validation refuses it.
    #[serde(default)]
    pub deprecated: bool,
    #[serde(default)]
    pub deprecated_in: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub key: String,
    pub column: String,
    pub sql_type: SqlType,
    pub field_number: u32,
    pub proto_name: String,
    pub proto_type: String,
    pub label: String,
    pub unit: String,
    pub tier: Tier,
    pub aggregates: Vec<Strategy>,
    /// Which aggregate levels carry this metric (OQ-5). Empty means raw only.
    #[serde(default)]
    pub levels: Option<Vec<String>>,
    #[serde(default)]
    pub legacy_rest_keys: Vec<String>,
    /// The frozen handler computes this value at read time rather than reading the
    /// column, so the column and the JSON key are not the same number. W1 owns the
    /// exact behaviour; the registry only records that the seam exists.
    #[serde(default)]
    pub legacy_read_time_computed: bool,
    /// Legacy JSON key for an *aggregate* column whose legacy name does not follow
    /// the convention. Only `rainincremental.total = ["period_rain"]` today.
    #[serde(default)]
    pub legacy_aggregate_rest_keys: BTreeMap<String, Vec<String>>,
    pub introduced_in: String,
    /// Deprecated metrics keep their identifiers forever (D-21). They stay in the
    /// raw table, leave the aggregates, and are omitted from the generated types.
    #[serde(default)]
    pub deprecated: bool,
    #[serde(default)]
    pub deprecated_in: Option<String>,
    /// Overrides `[defaults].mean_representation` for this metric.
    #[serde(default)]
    pub mean_representation: Option<MeanRepr>,
    #[serde(default)]
    pub note: Option<String>,
    /// Overrides the unit's `range` for this metric alone.
    #[serde(default)]
    pub range: Option<[f64; 2]>,
    /// Which unit choice applies to this metric. None: it is served in its stored unit.
    #[serde(default)]
    pub quantity: Option<String>,
    /// Overrides the unit's `decimals` for this metric alone.
    #[serde(default)]
    pub decimals: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The hypertable's time dimension and the aggregates' bucket source.
    Time,
    /// The aggregates' GROUP BY key.
    Partition,
    /// Present in the raw table and the reading types, absent from the aggregates.
    Attribute,
    /// Present in the protobuf and the reading types, absent from the raw DDL and
    /// the aggregates (N-14 / OQ-W4-2). Wire metadata rather than a measurement: a
    /// value the station reports that the database has no reason to store per row.
    ///
    /// It is the only dimension role that can be retired, and that is the point of
    /// it. The other three consume a PostgreSQL attribute number the moment the
    /// table is created, and an attribute number is never released; a `metadata`
    /// dimension's only allocated identifier is its protobuf field number, which
    /// `deprecated = true` keeps reserved forever exactly as it does for a metric.
    Metadata,
}

impl Role {
    /// Does this dimension occupy a column in the raw hypertable?
    pub fn stored(self) -> bool {
        !matches!(self, Role::Metadata)
    }

    /// Is the value absent-able, and therefore an `Option` / `| null` / non-required
    /// property in the generated types — and, for a stored dimension, a nullable column?
    ///
    /// Those are two claims, and they coincide only because `stored() && optional()`
    /// is today exactly `Attribute`: the DDL caller never sees a `Metadata` dimension,
    /// because `table_sql` iterates `stored_dimensions()`. A fifth role for which they
    /// disagreed would need them separated.
    pub fn optional(self) -> bool {
        matches!(self, Role::Attribute | Role::Metadata)
    }

    /// May this dimension's identifiers be retired? See `Role::Metadata`.
    pub fn retirable(self) -> bool {
        matches!(self, Role::Metadata)
    }

    pub fn name(self) -> &'static str {
        match self {
            Role::Time => "time",
            Role::Partition => "partition",
            Role::Attribute => "attribute",
            Role::Metadata => "metadata",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Core,
    Extended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeanRepr {
    /// Two columns: `<col>_sum double precision` and `<col>_count bigint`.
    SumCount,
    /// One column: `<col>_stats` holding a Toolkit `statssummary1`.
    StatsAgg,
}

impl MeanRepr {
    pub fn name(self) -> &'static str {
        match self {
            MeanRepr::SumCount => "sum_count",
            MeanRepr::StatsAgg => "stats_agg",
        }
    }

    /// The inverse of `name`, for reading a snapshot entry back (N-13).
    pub fn from_name(s: &str) -> Option<MeanRepr> {
        Some(match s {
            "sum_count" => MeanRepr::SumCount,
            "stats_agg" => MeanRepr::StatsAgg,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    Mean,
    Min,
    Max,
    /// Bucket total, e.g. rainfall accumulated over the bucket.
    Total,
    /// Vector mean of an angle. Three composable columns, never an arithmetic mean.
    CircularMean,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SqlType {
    Float4,
    Int4,
    Int8,
    Text,
    Timestamptz,
}

impl SqlType {
    /// The inverse of `ddl`. The committed snapshot stores the DDL spelling, and N-13
    /// renders an aggregate level out of snapshot entries, so the round trip has to exist.
    pub fn from_ddl(s: &str) -> Option<SqlType> {
        Some(match s {
            "float4" => SqlType::Float4,
            "int4" => SqlType::Int4,
            "int8" => SqlType::Int8,
            "text" => SqlType::Text,
            "timestamptz" => SqlType::Timestamptz,
            _ => return None,
        })
    }

    pub fn ddl(self) -> &'static str {
        match self {
            SqlType::Float4 => "float4",
            SqlType::Int4 => "int4",
            SqlType::Int8 => "int8",
            SqlType::Text => "text",
            SqlType::Timestamptz => "timestamptz",
        }
    }
    pub fn numeric(self) -> bool {
        matches!(self, SqlType::Float4 | SqlType::Int4 | SqlType::Int8)
    }
    pub fn rust(self) -> &'static str {
        match self {
            SqlType::Float4 => "f32",
            SqlType::Int4 => "i32",
            SqlType::Int8 => "i64",
            SqlType::Text => "String",
            SqlType::Timestamptz => "DateTime<Utc>",
        }
    }
    pub fn ts(self) -> &'static str {
        match self {
            SqlType::Text => "string",
            SqlType::Timestamptz => "string",
            _ => "number",
        }
    }
    /// OpenAPI (type, format).
    pub fn openapi(self) -> (&'static str, Option<&'static str>) {
        match self {
            SqlType::Float4 => ("number", Some("float")),
            SqlType::Int4 => ("integer", Some("int32")),
            SqlType::Int8 => ("integer", Some("int64")),
            SqlType::Text => ("string", None),
            SqlType::Timestamptz => ("string", Some("date-time")),
        }
    }
}

impl fmt::Display for SqlType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.ddl())
    }
}

impl fmt::Display for Strategy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl Strategy {
    /// The inverse of `name`, for reading a snapshot entry back (N-13).
    pub fn from_name(s: &str) -> Option<Strategy> {
        Some(match s {
            "mean" => Strategy::Mean,
            "min" => Strategy::Min,
            "max" => Strategy::Max,
            "total" => Strategy::Total,
            "circular_mean" => Strategy::CircularMean,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Strategy::Mean => "mean",
            Strategy::Min => "min",
            Strategy::Max => "max",
            Strategy::Total => "total",
            Strategy::CircularMean => "circular_mean",
        }
    }
}

/// One physical column of one aggregate view.
///
/// `from_raw` and `from_level` are the two halves of H-3: a level reads the level
/// below it, never raw, except for the first level in the hierarchy. Both forms are
/// produced here, from the same place, so a caller cannot accidentally emit the
/// naive form — which is the point. H-1 (widened accumulator) and H-2 (nulled count)
/// are likewise properties of these strings and of nothing else.
pub struct AggColumn {
    pub name: String,
    pub sql_type: &'static str,
    pub from_raw: String,
    pub from_level: String,
    pub strategy: Strategy,
}

/// The unit of a value that is a clock reading in epoch milliseconds. v2 serves it as a
/// timestamp, so it is neither converted nor rounded.
pub const EPOCH_UNIT: &str = "ms_epoch";

impl Metric {
    /// Whether v2 serves this metric as a number, which is what `decimals` applies to.
    pub fn served_as_number(&self) -> bool {
        self.sql_type.numeric() && self.unit != EPOCH_UNIT
    }

    pub fn mean_repr(&self, defaults: &Defaults) -> MeanRepr {
        self.mean_representation
            .unwrap_or(defaults.mean_representation)
    }

    pub fn levels<'a>(&'a self, defaults: &'a Defaults) -> &'a [String] {
        match &self.levels {
            Some(l) => l,
            None => &defaults.levels,
        }
    }

    pub fn in_level(&self, defaults: &Defaults, level: &str) -> bool {
        !self.deprecated
            && !self.aggregates.is_empty()
            && self.levels(defaults).iter().any(|l| l == level)
    }

    /// Expand this metric into the aggregate columns its strategies require.
    pub fn agg_columns(&self, defaults: &Defaults) -> Vec<AggColumn> {
        agg_columns_for(
            &self.column,
            self.sql_type,
            &self.aggregates,
            self.mean_repr(defaults),
        )
    }
}

/// `Metric::agg_columns` without the `Metric`.
///
/// Free-standing because N-13 renders the *previous* definition of an aggregate level
/// out of `metrics/snapshot.toml`, whose entries carry a column, a SQL type, a strategy
/// list and a mean representation and nothing else. Rendering both sides through one
/// function is the point: a second copy of these expressions is a second place for H-1,
/// H-2 and D-13 to be got wrong.
pub fn agg_columns_for(
    column: &str,
    sql_type: SqlType,
    aggregates: &[Strategy],
    repr: MeanRepr,
) -> Vec<AggColumn> {
    let c = column;
    let ty = sql_type.ddl();
    let mut out = Vec::new();
    for s in aggregates {
        match s {
            Strategy::Mean => match repr {
                MeanRepr::SumCount => {
                    out.push(AggColumn {
                        name: format!("{c}_sum"),
                        sql_type: "double precision",
                        // H-1: the accumulator is wider than the column.
                        from_raw: format!("sum({c}::double precision)"),
                        from_level: format!("sum({c}_sum)"),
                        strategy: *s,
                    });
                    out.push(AggColumn {
                        name: format!("{c}_count"),
                        sql_type: "bigint",
                        // H-2: a zero count is stored as NULL, not as 0.
                        //
                        // The ::bigint on the roll-up is load-bearing, not cosmetic.
                        // sum(bigint) returns numeric, so without it every level above
                        // the first declares its count columns numeric while this
                        // struct — and generated/rust/aggregates.rs with it — says
                        // bigint. The consequences are not subtle: mw_mean is declared
                        // (double precision, bigint) and numeric does not implicitly
                        // narrow, so `mw_mean(c_sum, c_count)` fails outright on three
                        // of /span's four bands, and sqlx decodes the column into the
                        // wrong Rust type on all three. Found by running the query
                        // (docs/database-schema.md §6, measurement 1), not by reading
                        // the SQL. A count also has no business being variable-length.
                        from_raw: format!("nullif(count({c}), 0)"),
                        from_level: format!("nullif(sum({c}_count), 0)::bigint"),
                        strategy: *s,
                    });
                }
                MeanRepr::StatsAgg => out.push(AggColumn {
                    name: format!("{c}_stats"),
                    sql_type: "statssummary1",
                    from_raw: format!("stats_agg({c}::double precision)"),
                    from_level: format!("rollup({c}_stats)"),
                    strategy: *s,
                }),
            },
            Strategy::Min => out.push(AggColumn {
                name: format!("{c}_min"),
                sql_type: ty,
                from_raw: format!("min({c})"),
                from_level: format!("min({c}_min)"),
                strategy: *s,
            }),
            Strategy::Max => out.push(AggColumn {
                name: format!("{c}_max"),
                sql_type: ty,
                from_raw: format!("max({c})"),
                from_level: format!("max({c}_max)"),
                strategy: *s,
            }),
            Strategy::Total => out.push(AggColumn {
                name: format!("{c}_total"),
                sql_type: "double precision",
                // H-1 again: a total is a sum.
                from_raw: format!("sum({c}::double precision)"),
                from_level: format!("sum({c}_total)"),
                strategy: *s,
            }),
            Strategy::CircularMean => {
                // D-13: sine sum, cosine sum, count. Verified to compose through
                // all three levels to within 3e-12 degrees. There is no column
                // here that holds a finished angle.
                out.push(AggColumn {
                    name: format!("{c}_sin_sum"),
                    sql_type: "double precision",
                    from_raw: format!("sum(sind({c}::double precision))"),
                    from_level: format!("sum({c}_sin_sum)"),
                    strategy: *s,
                });
                out.push(AggColumn {
                    name: format!("{c}_cos_sum"),
                    sql_type: "double precision",
                    from_raw: format!("sum(cosd({c}::double precision))"),
                    from_level: format!("sum({c}_cos_sum)"),
                    strategy: *s,
                });
                out.push(AggColumn {
                    name: format!("{c}_dir_count"),
                    sql_type: "bigint",
                    // ::bigint for the same reason as `_count` above.
                    from_raw: format!("nullif(count({c}), 0)"),
                    from_level: format!("nullif(sum({c}_dir_count), 0)::bigint"),
                    strategy: *s,
                });
            }
        }
    }
    out
}

impl Registry {
    /// The believable range for `m`: its own, else its unit's.
    pub fn range_of(&self, m: &Metric) -> Option<[f64; 2]> {
        m.range.or_else(|| {
            self.units
                .iter()
                .find(|u| u.name == m.unit)
                .and_then(|u| u.range)
        })
    }

    pub fn load(path: &Path) -> Result<Registry, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Registry::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The registry with its `derived = true` metrics split out of `metrics`.
    ///
    /// Each `[[metric]]` is deserialised on its own so that an error names the metric:
    /// splitting the array costs the line numbers `toml::from_str` would have given.
    pub fn parse(text: &str) -> Result<Registry, String> {
        let mut table: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
        let entries = match table.remove("metric") {
            None => Vec::new(),
            Some(toml::Value::Array(a)) => a,
            Some(_) => return Err("`metric` must be an array of tables ([[metric]])".into()),
        };
        let mut reg: Registry = toml::Value::Table(table)
            .try_into()
            .map_err(|e: toml::de::Error| e.to_string())?;
        for entry in entries {
            let key = entry
                .get("key")
                .and_then(toml::Value::as_str)
                .unwrap_or("?")
                .to_string();
            let derived = entry.get("derived").and_then(toml::Value::as_bool) == Some(true);
            let err = |e: toml::de::Error| format!("metric '{key}': {}", e.to_string().trim());
            if derived {
                reg.derived.push(entry.try_into().map_err(err)?);
            } else {
                reg.metrics.push(entry.try_into().map_err(err)?);
            }
        }
        Ok(reg)
    }

    pub fn unit(&self, name: &str) -> Option<&Unit> {
        self.units.iter().find(|u| u.name == name)
    }

    pub fn quantity(&self, name: &str) -> Option<&Quantity> {
        self.quantities.iter().find(|q| q.name == name)
    }

    /// Derived metrics the generated types carry, in protobuf field-number order.
    pub fn live_derived(&self) -> Vec<&DerivedMetric> {
        let mut v: Vec<&DerivedMetric> = self.derived.iter().filter(|d| !d.deprecated).collect();
        v.sort_by_key(|d| d.field_number);
        v
    }

    /// A metric's decimal places: its own, else its unit's.
    pub fn decimals_of(&self, unit: &str, own: Option<u8>) -> Option<u8> {
        own.or_else(|| self.unit(unit).and_then(|u| u.decimals))
    }

    /// Metrics in protobuf field-number order — the canonical emission order, so that
    /// output does not depend on how the TOML happens to be arranged.
    pub fn metrics_ordered(&self) -> Vec<&Metric> {
        let mut v: Vec<&Metric> = self.metrics.iter().collect();
        v.sort_by_key(|m| m.field_number);
        v
    }

    pub fn live_metrics(&self) -> Vec<&Metric> {
        self.metrics_ordered()
            .into_iter()
            .filter(|m| !m.deprecated)
            .collect()
    }

    /// Dimensions the generated types and the protobuf carry. A deprecated dimension
    /// keeps its identifiers and leaves every artefact, as a deprecated metric does.
    pub fn live_dimensions(&self) -> Vec<&Dimension> {
        self.dimensions.iter().filter(|d| !d.deprecated).collect()
    }

    /// Dimensions that are columns of the raw hypertable. A `metadata` dimension is
    /// not one: it reaches the daemon on the wire and is never written per row.
    ///
    /// Deliberately not filtered on `deprecated`. Storage and deprecation are
    /// orthogonal, exactly as they are for a metric — `table_sql` emits every metric
    /// including the deprecated ones, because a retired column stays in the raw table
    /// with its identifiers (D-21) and only leaves the aggregates and the generated
    /// types. Today no stored dimension can be deprecated, so the two filters would
    /// agree; if `Role::retirable` ever admits a stored role, filtering here would
    /// silently delete a live column from the DDL instead.
    pub fn stored_dimensions(&self) -> Vec<&Dimension> {
        self.dimensions.iter().filter(|d| d.role.stored()).collect()
    }

    pub fn time_column(&self) -> &Dimension {
        self.dimensions
            .iter()
            .find(|d| d.role == Role::Time)
            .expect("validated: exactly one time dimension")
    }

    pub fn partition_column(&self) -> &Dimension {
        self.dimensions
            .iter()
            .find(|d| d.role == Role::Partition)
            .expect("validated: exactly one partition dimension")
    }

    pub fn level(&self, name: &str) -> Option<&Level> {
        self.levels.iter().find(|l| l.name == name)
    }

    /// Aggregate columns of one level, in canonical order.
    pub fn level_columns(&self, level: &str) -> Vec<(&Metric, AggColumn)> {
        let mut out = Vec::new();
        for m in self.metrics_ordered() {
            if m.in_level(&self.defaults, level) {
                for c in m.agg_columns(&self.defaults) {
                    out.push((m, c));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRELUDE: &str = r#"
schema_version = 1
[defaults]
mean_representation = "sum_count"
levels = ["1m"]
[[level]]
name = "1m"
bucket = "1 minute"
source = "raw"
[[dimension]]
key = "time"
column = "time"
sql_type = "timestamptz"
role = "time"
field_number = 1
proto_name = "readingTimestamp"
proto_type = "google.protobuf.Timestamp"
label = "Time"
introduced_in = "0.1.0"
[[dimension]]
key = "station_id"
column = "station_id"
sql_type = "text"
role = "partition"
field_number = 221
proto_name = "station_id"
proto_type = "string"
label = "Station"
introduced_in = "0.1.0"
[[unit]]
name = "degF"
label = "°F"
range = [-100.0, 160.0]
"#;

    #[test]
    fn a_derived_metric_is_split_from_the_stored_ones() {
        let reg = Registry::parse(&format!(
            "{PRELUDE}\n[[metric]]\nkey = \"dew_point\"\nderived = true\nfield_number = 232\n\
             label = \"Dew point\"\nunit = \"degF\"\nquantity = \"temperature\"\n\
             decimals = 1\nintroduced_in = \"0.2.0\"\n"
        ))
        .expect("parses");
        assert!(reg.metrics.iter().all(|m| m.key != "dew_point"));
        assert_eq!(reg.derived.len(), 1);
        assert_eq!(reg.derived[0].field_number, 232);
    }

    #[test]
    fn a_derived_metric_may_not_carry_a_column() {
        let err = Registry::parse(&format!(
            "{PRELUDE}\n[[metric]]\nkey = \"x\"\nderived = true\ncolumn = \"x\"\nfield_number = 300\n\
             label = \"X\"\nunit = \"degF\"\nintroduced_in = \"0.2.0\"\n"
        ))
        .expect_err("a derived metric has no column");
        assert!(err.contains("unknown field `column`"), "{err}");
        assert!(err.contains("metric 'x'"), "{err}");
    }

    #[test]
    fn the_shipped_registry_parses_and_keeps_its_stored_metrics() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let text = std::fs::read_to_string(root.join("metrics/registry.toml")).expect("reads");
        let reg = Registry::parse(&text).expect("parses");
        assert!(reg.metrics.iter().any(|m| m.key == "out_temp"));
        assert!(reg.metrics.iter().all(|m| !m.column.is_empty()));
    }
}
