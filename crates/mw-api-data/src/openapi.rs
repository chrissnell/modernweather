//! The JSON half's OpenAPI document, derived from the body types and the handlers'
//! `#[utoipa::path]` attributes in [`crate::component`]. `cargo xtask data-schema` writes it
//! to `openapi/data.json` in the generated tree, and `--check` fails CI when the two
//! disagree.
//!
//! The lists the metric registry owns (metric names, presets, each quantity's unit choices,
//! the aggregates) are read from it here rather than written out, so a new metric or unit
//! reaches the document by regenerating it.

use std::borrow::Cow;

use mw_types::units::Preset;
use mw_types::{DERIVED, METRICS, QUANTITIES};
use utoipa::openapi::schema::{
    AnyOfBuilder, ArrayBuilder, ObjectBuilder, Schema, SchemaType, Type,
};
use utoipa::openapi::{Ref, RefOr};
use utoipa::{PartialSchema, ToSchema};

use crate::params::{aggregate_name, AGGREGATES};

fn string_enum<I: IntoIterator<Item = &'static str>>(
    description: &str,
    values: I,
) -> RefOr<Schema> {
    ObjectBuilder::new()
        .schema_type(Type::String)
        .description(Some(description))
        .enum_values(Some(values))
        .into()
}

/// A schema whose values come from the registry: `$name` is its component name.
macro_rules! registry_schema {
    ($(#[$doc:meta])* $ty:ident, $name:literal, $body:expr) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $ty;

        impl PartialSchema for $ty {
            fn schema() -> RefOr<Schema> {
                $body
            }
        }

        impl ToSchema for $ty {
            fn name() -> Cow<'static, str> {
                Cow::Borrowed($name)
            }
        }
    };
}

registry_schema!(
    /// Every key a value is served under: the stored metrics and the derived ones.
    MetricName,
    "MetricName",
    string_enum(
        "A metric's name. `GET /data/v2/metrics` gives each one's label and kind.",
        METRICS
            .iter()
            .map(|m| m.name)
            .chain(DERIVED.iter().map(|d| d.name)),
    )
);

registry_schema!(
    /// The `units=` presets.
    UnitPreset,
    "UnitPreset",
    string_enum(
        "A set of units. Without one, the website's own choice.",
        Preset::ALL.iter().map(|p| p.code()),
    )
);

registry_schema!(
    /// One summary a history keeps per step.
    Aggregate,
    "Aggregate",
    string_enum(
        "A summary of each step: `circular_mean` is for wind direction.",
        AGGREGATES.iter().map(|s| aggregate_name(*s)),
    )
);

registry_schema!(
    /// A forecast period's key, for `fields=`.
    ForecastField,
    "ForecastField",
    string_enum(
        "A key of each forecast period.",
        crate::forecast::Period::FIELDS,
    )
);

registry_schema!(
    /// A served value: a number, text, an RFC 3339 time, or `null` for no value.
    ServedValue,
    "ServedValue",
    ObjectBuilder::new()
        .schema_type(SchemaType::from_iter([
            Type::Number,
            Type::String,
            Type::Null
        ]))
        .description(Some(
            "A number in the unit `units` names for it, text, an RFC 3339 time, or null \
             for no value.",
        ))
        .into()
);

/// `schema` as an object, which every derived body schema is.
fn object(schema: RefOr<Schema>) -> utoipa::openapi::schema::Object {
    match schema {
        RefOr::T(Schema::Object(o)) => o,
        _ => unreachable!("a derived struct's schema is an object"),
    }
}

registry_schema!(
    /// A forecast period cut down by `fields=`: [`crate::forecast::Period`] with every key
    /// optional.
    PeriodFields,
    "PeriodFields",
    {
        let mut o = object(<crate::forecast::Period as PartialSchema>::schema());
        o.required.clear();
        o.description = Some(
            "A period cut down by `fields=`: only the keys named are present, in the \
             order `Period` lists them."
                .into(),
        );
        RefOr::T(Schema::Object(o))
    }
);

registry_schema!(
    /// A forecast cut down by `fields=`.
    ForecastFields,
    "ForecastFields",
    {
        let mut o = object(<crate::forecast::ForecastBody as PartialSchema>::schema());
        o.properties.insert(
            "periods".into(),
            ArrayBuilder::new()
                .items(Ref::from_schema_name(PeriodFields::name()))
                .into(),
        );
        o.description = Some(
            "A forecast asked for with `fields=`: each period has only the keys named, and \
             `units` only their units."
                .into(),
        );
        RefOr::T(Schema::Object(o))
    }
);

registry_schema!(
    /// The forecast's answer: whole, or narrowed by `fields=`.
    ForecastAnswer,
    "ForecastAnswer",
    AnyOfBuilder::new()
        .item(Ref::from_schema_name(crate::forecast::ForecastBody::name()))
        .item(Ref::from_schema_name(ForecastFields::name()))
        .description(Some(
            "`Forecast` without `fields=`, or `ForecastFields` with it.",
        ))
        .into()
);

/// The choices for one quantity's `units` override, as the registry lists them.
fn choices(quantity: &str) -> RefOr<Schema> {
    let choices = QUANTITIES
        .iter()
        .find(|q| q.name == quantity)
        .map(|q| q.choices)
        .unwrap_or_default();
    string_enum(
        &format!("The unit for every {quantity} value, on top of the preset."),
        choices.iter().copied(),
    )
}

registry_schema!(TemperatureUnit, "TemperatureUnit", choices("temperature"));
registry_schema!(SpeedUnit, "SpeedUnit", choices("speed"));
registry_schema!(PressureUnit, "PressureUnit", choices("pressure"));
registry_schema!(RainUnit, "RainUnit", choices("rain"));
registry_schema!(SnowUnit, "SnowUnit", choices("snow"));
registry_schema!(DistanceUnit, "DistanceUnit", choices("distance"));

/// The unit choice every endpoint with values takes. Parsed by [`crate::params::units`].
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[expect(
    dead_code,
    reason = "a schema declaration; the handlers parse the raw query"
)]
pub struct UnitParams {
    /// A preset. Without one, the website's own choice; the overrides below go on top.
    #[param(value_type = Option<UnitPreset>)]
    units: Option<String>,
    #[param(value_type = Option<TemperatureUnit>)]
    temperature: Option<String>,
    #[param(value_type = Option<SpeedUnit>)]
    speed: Option<String>,
    #[param(value_type = Option<PressureUnit>)]
    pressure: Option<String>,
    /// Rain amounts and evapotranspiration; rain rate follows as in/h or mm/h.
    #[param(value_type = Option<RainUnit>)]
    rain: Option<String>,
    #[param(value_type = Option<SnowUnit>)]
    snow: Option<String>,
    #[param(value_type = Option<DistanceUnit>)]
    distance: Option<String>,
}

/// `metrics=`, a comma list. Parsed by [`crate::params::metrics`].
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[expect(
    dead_code,
    reason = "a schema declaration; the handlers parse the raw query"
)]
pub struct MetricsParam {
    /// Only these metrics, comma-separated. Without it, every metric the station has.
    #[param(value_type = Option<Vec<MetricName>>, style = Form, explode = false)]
    metrics: Option<String>,
}

/// `units_map=`. Parsed by [`crate::params::units_map`].
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[expect(
    dead_code,
    reason = "a schema declaration; the handlers parse the raw query"
)]
pub struct UnitsMapParam {
    /// `false` leaves each reading's `units` object out. The unit codes follow from the
    /// unit parameters, so a client that sent them may not need them back. Default `true`.
    units_map: Option<bool>,
}

/// `stations=`, a comma list. Parsed by [`crate::params::stations`].
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[expect(
    dead_code,
    reason = "a schema declaration; the handlers parse the raw query"
)]
pub struct StationsParam {
    /// Station ids, comma-separated, at most 100. Without it, every station the website
    /// can see.
    #[param(value_type = Option<Vec<i64>>, style = Form, explode = false)]
    stations: Option<String>,
}

/// `span=`. Parsed by [`crate::forecast`].
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[expect(
    dead_code,
    reason = "a schema declaration; the handlers parse the raw query"
)]
pub struct SpanParam {
    /// `daily` (the default), ten days; or `hourly`, the next 24 hours.
    #[param(value_type = Option<crate::forecast::Span>)]
    span: Option<String>,
}

/// The forecast's narrowing options. Parsed by [`crate::forecast::handle`].
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[expect(
    dead_code,
    reason = "a schema declaration; the handlers parse the raw query"
)]
pub struct ForecastParams {
    /// Only the first this many days, 1 to 10. For the daily forecast only.
    #[param(minimum = 1, maximum = 10)]
    days: Option<u32>,
    /// Only the first this many hours, 1 to 24. For `span=hourly` only.
    #[param(minimum = 1, maximum = 24)]
    hours: Option<u32>,
    /// Only these period keys, and their units, are sent. Without it, every key is.
    #[param(value_type = Option<Vec<ForecastField>>, style = Form, explode = false)]
    fields: Option<String>,
}

/// History's range, step and summaries. Parsed by [`crate::history::plan`].
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[expect(
    dead_code,
    reason = "a schema declaration; the handlers parse the raw query"
)]
pub struct HistoryParams {
    /// The first point, included; moved back to the step's grid. RFC 3339, seconds optional
    /// (`2026-12-13T00:00Z`). Without `from` or `range`, 24 hours before `to`.
    #[param(value_type = Option<chrono::DateTime<chrono::Utc>>)]
    from: Option<String>,
    /// The end, not included; moved forward to the step's grid. Without it, now.
    #[param(value_type = Option<chrono::DateTime<chrono::Utc>>)]
    to: Option<String>,
    /// A length instead of `from`, such as `6h` or `7d`. Not with `from`.
    #[param(pattern = "^[0-9]+[mhd]$", example = "24h")]
    range: Option<String>,
    /// The time between points, such as `15m`, `1h` or `1d`: a whole number of the stored
    /// size the range reads from. Without it, that size.
    #[param(pattern = "^[0-9]+[mhd]$", example = "1h")]
    step: Option<String>,
    /// Only these metrics, comma-separated. Without it, everything the station records
    /// that has a history.
    #[param(value_type = Option<Vec<MetricName>>, style = Form, explode = false)]
    metrics: Option<String>,
    /// Only these summaries, comma-separated. Without it, every one each metric keeps.
    #[param(value_type = Option<Vec<Aggregate>>, style = Form, explode = false)]
    aggregates: Option<String>,
}

/// `{station}` in every per-station path.
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
#[expect(
    dead_code,
    reason = "a schema declaration; the handlers parse the raw path"
)]
pub struct StationPath {
    /// The station's id, from `GET /data/v2/stations`. It never changes and is never
    /// reused. Anything else, or a station this website cannot see, is `404`.
    station: i64,
}

/// The `304` every endpoint answers a current `If-None-Match` with.
#[derive(Debug, utoipa::IntoResponses)]
pub enum NotModified {
    /// The request's `If-None-Match` names the current `ETag`.
    #[response(status = 304)]
    NotModified,
}

/// `X-API-Key`, which every operation requires.
struct ApiKeyScheme;

impl utoipa::Modify for ApiKeyScheme {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::security::{ApiKey, ApiKeyValue, SecurityScheme};
        openapi
            .components
            .get_or_insert_with(Default::default)
            .add_security_scheme(
                "api_key",
                SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::with_description(
                    "X-API-Key",
                    "The website's JSON data API key, from its Features page.",
                ))),
            );
    }
}

/// The derived document.
#[derive(Debug, utoipa::OpenApi)]
#[openapi(
    info(
        title = "ModernWeather weather data API",
        version = "2",
        description = "Read-only weather data for the stations a website can see: readings, \
                       history, forecast, alerts and almanac, in the units the client asks \
                       for. The website is chosen by the request's Host, and every request \
                       must send that website's API key, set in its Features, in an \
                       X-API-Key header; without it the answer is a plain 404. Values are null \
                       when there is none; times are RFC 3339 UTC. Every JSON answer carries \
                       an ETag and answers If-None-Match with 304. The same answers are \
                       served over gRPC as modernweather.data.v2.WeatherData. See \
                       docs/data-api-v2.md. GENERATED from crates/mw-api-data by \
                       `cargo xtask data-schema`. DO NOT EDIT."
    ),
    paths(
        crate::component::site,
        crate::component::stations,
        crate::component::station,
        crate::component::reading,
        crate::component::readings,
        crate::component::readings_stream,
        crate::component::history,
        crate::component::forecast,
        crate::component::alerts,
        crate::component::almanac,
        crate::component::metrics,
    ),
    components(schemas(
        MetricName,
        UnitPreset,
        Aggregate,
        ForecastField,
        PeriodFields,
        ForecastFields,
        ForecastAnswer,
        ServedValue,
        TemperatureUnit,
        SpeedUnit,
        PressureUnit,
        RainUnit,
        SnowUnit,
        DistanceUnit,
        crate::error::ErrorBody,
        crate::site::SiteBody,
        crate::site::Roles,
        crate::site::Radar,
        crate::station::Stations,
        crate::station::StationBody,
        crate::station::Status,
        crate::station::Location,
        crate::station::SiteLink,
        crate::reading::Readings,
        crate::reading::ReadingBody,
        crate::history::History,
        crate::history::Series,
        crate::forecast::Span,
        crate::forecast::ForecastBody,
        crate::forecast::Period,
        crate::alerts::AlertsBody,
        mw_pipeline::alerts::AlertDto,
        mw_pipeline::alerts::text::Level,
        mw_pipeline::alerts::text::Sections,
        crate::almanac::AlmanacBody,
        crate::almanac::Sun,
        crate::almanac::Moon,
        crate::almanac::Record,
        crate::catalogue::Catalogue,
        crate::catalogue::UnitEntry,
        crate::catalogue::MetricEntry,
    )),
    modifiers(&ApiKeyScheme),
    security(("api_key" = [])),
    tags(
        (name = "stations", description = "The stations this website can see"),
        (name = "readings", description = "Latest readings and history"),
        (name = "forecast", description = "Forecast, alerts and almanac"),
        (name = "catalogue", description = "Metric and unit labels"),
    )
)]
pub struct ApiDoc;

/// The document as `cargo xtask data-schema` commits it: pretty, sorted (utoipa's maps are
/// `BTreeMap`s without `preserve_order`) and ending in a newline, so two runs give the same
/// bytes.
pub fn openapi_json() -> Result<String, serde_json::Error> {
    use utoipa::OpenApi as _;
    let mut json = ApiDoc::openapi().to_pretty_json()?;
    json.push('\n');
    Ok(json)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use axum::http::StatusCode;
    use mw_component::{Alert, AlmanacRecord, Forecast};
    use mw_types::StationKey;
    use serde_json::{json, Value};
    use utoipa::{IntoParams, OpenApi};

    use super::*;
    use crate::config::WebsiteView;
    use crate::testing::{get, reading, site, station, Db, World};

    fn doc() -> Value {
        serde_json::from_str(&openapi_json().expect("the document serialises")).expect("JSON")
    }

    #[test]
    fn the_document_is_byte_identical_across_runs() {
        let a = openapi_json().expect("serialises");
        assert_eq!(a, openapi_json().expect("serialises"));
        assert!(a.ends_with("}\n"));
    }

    #[test]
    fn every_quantity_the_registry_has_is_a_parameter() {
        let documented: BTreeSet<String> = UnitParams::into_params(|| None)
            .into_iter()
            .map(|p| p.name)
            .filter(|n| n != "units")
            .collect();
        let registry: BTreeSet<String> = QUANTITIES.iter().map(|q| q.name.to_owned()).collect();
        assert_eq!(documented, registry);
    }

    #[test]
    fn every_path_is_under_data_v2() {
        let doc = ApiDoc::openapi();
        assert_eq!(doc.paths.paths.len(), 11);
        for path in doc.paths.paths.keys() {
            assert!(path.starts_with("/data/v2/"), "{path}");
        }
    }

    /// Two stations: one reporting, with a forecast, alerts, records and history; and a
    /// snow gauge with no location and no reading, for the `null`s.
    fn world() -> World {
        let backyard = StationKey::new("backyard");
        let mut db = Db::default();
        let daily = include_str!("testdata/forecast-240.json");
        for span in [240, 24] {
            db.forecasts.insert(
                (backyard.clone(), span),
                Forecast {
                    updated_at: chrono::Utc::now(),
                    data: daily.into(),
                },
            );
        }
        db.alerts.insert(
            backyard.clone(),
            vec![Alert {
                alert_id: "a1".into(),
                issued_at: None,
                begins_at: Some("2026-12-14T17:00:00Z".parse().expect("an instant")),
                expires_at: None,
                name: "WINTER STORM WARNING".into(),
                color: String::new(),
                body: "* WHAT...Snow.\n\n* WHERE...Denver.".into(),
                body_full: "URGENT\nNational Weather Service Boulder CO\n".into(),
                data: r#"{"id":"a1","details":{"type":"WS.W"}}"#.into(),
            }],
        );
        let record = |name: &str, value: f32, wind_dir: Option<f32>| AlmanacRecord {
            record: name.into(),
            value,
            observed_at: "2025-07-02T21:10:00Z".parse().expect("an instant"),
            wind_dir,
        };
        db.almanac.insert(
            backyard.clone(),
            vec![
                record("high_temp", 102.0, None),
                record("high_wind_speed", 61.0, Some(270.0)),
            ],
        );
        let now =
            chrono::DurationRound::duration_trunc(chrono::Utc::now(), chrono::Duration::minutes(1))
                .expect("in range");
        db.history.insert(
            backyard.clone(),
            vec![mw_component::RangeBucket {
                bucket: now - chrono::Duration::minutes(10),
                values: vec![
                    Some(mw_component::Partial::Mean {
                        sum: 100.0,
                        count: 2.0,
                    }),
                    Some(mw_component::Partial::Min(49.0)),
                    Some(mw_component::Partial::Max(51.0)),
                ],
            }],
        );
        let mut r = reading("backyard", 1);
        r.out_temp = Some(50.0);
        r.out_humidity = Some(40.0);
        r.wind_speed = Some(7.0);
        r.wind_dir = Some(270.0);
        r.extra_text1 = Some("hello".into());
        World {
            websites: vec![WebsiteView {
                primary_station: Some(backyard.clone()),
                snow_station: Some(StationKey::new("gauge")),
                ..site(1, "backyard.test")
            }],
            stations: vec![
                station(2, "backyard", Some((39.7, -105.0))),
                station(3, "gauge", None),
            ],
            snapshots: vec![(backyard, r)],
            db: Some(db),
        }
    }

    /// Requests that between them reach every path, the `null`s and each error status.
    const REQUESTS: &[(&str, u16)] = &[
        ("/data/v2/site", 200),
        ("/data/v2/stations", 200),
        ("/data/v2/stations?units=metric", 200),
        ("/data/v2/stations/2", 200),
        ("/data/v2/stations/3", 200),
        ("/data/v2/stations/99", 404),
        ("/data/v2/stations/x", 404),
        ("/data/v2/stations/2/reading", 200),
        (
            "/data/v2/stations/2/reading?units=metric&speed=kn&metrics=out_temp,dew_point",
            200,
        ),
        ("/data/v2/stations/2/reading?speed=degC", 400),
        ("/data/v2/stations/3/reading", 200),
        ("/data/v2/readings", 200),
        ("/data/v2/stations/2/reading?units_map=false", 200),
        ("/data/v2/readings?stations=3,2", 200),
        ("/data/v2/readings?units_map=false", 200),
        ("/data/v2/readings/stream?stations=99", 404),
        ("/data/v2/stations/2/history?range=3h&metrics=out_temp", 200),
        (
            "/data/v2/stations/2/history?range=3h&metrics=out_temp&aggregates=max",
            200,
        ),
        (
            "/data/v2/stations/2/history?range=3h&from=2026-12-01T00:00Z",
            400,
        ),
        ("/data/v2/stations/2/forecast", 200),
        ("/data/v2/stations/2/forecast?span=hourly&units=uk", 200),
        ("/data/v2/stations/2/forecast?span=weekly", 400),
        ("/data/v2/stations/2/forecast?days=3", 200),
        ("/data/v2/stations/2/forecast?days=7&fields=date,pop", 200),
        (
            "/data/v2/stations/2/forecast?span=hourly&hours=5&fields=time,temp",
            200,
        ),
        ("/data/v2/stations/2/forecast?days=11", 400),
        ("/data/v2/stations/2/alerts", 200),
        ("/data/v2/stations/2/almanac?units=metric", 200),
        ("/data/v2/stations/3/almanac", 200),
        ("/data/v2/metrics", 200),
    ];

    /// Every answer the router gives is what the document says it gives, and every path
    /// in the document is one the router serves.
    #[tokio::test]
    async fn every_answer_matches_the_document() {
        let doc = doc();
        let h = world().handlers();
        let mut reached = BTreeSet::new();
        for (path, want) in REQUESTS {
            let (status, _, body) = get(&h, "backyard.test", path, &[]).await;
            assert_eq!(status.as_u16(), *want, "{path}: {body}");
            let template = template(&doc, path);
            reached.insert(template.clone());
            let schema = doc
                .pointer(&format!(
                    "/paths/{}/get/responses/{want}/content/application~1json/schema",
                    template.replace('~', "~0").replace('/', "~1")
                ))
                .unwrap_or_else(|| panic!("{template} documents no {want} body"));
            let mut errors = Vec::new();
            check(&doc, schema, &body, "$", &mut errors);
            assert!(errors.is_empty(), "{path}:\n  {}", errors.join("\n  "));
        }
        let documented: BTreeSet<String> = doc["paths"]
            .as_object()
            .expect("paths")
            .keys()
            .cloned()
            .collect();
        assert_eq!(reached, documented, "a documented path no request reached");
    }

    /// The forecast's 200 is `anyOf`, which a whole forecast missing a key would still pass
    /// through `ForecastFields`: hold whole answers to `Forecast` itself.
    #[tokio::test]
    async fn a_whole_forecast_matches_forecast_and_a_narrowed_one_does_not() {
        let doc = doc();
        let h = world().handlers();
        let forecast = json!({"$ref": "#/components/schemas/Forecast"});
        for path in [
            "/data/v2/stations/2/forecast",
            "/data/v2/stations/2/forecast?days=3",
            "/data/v2/stations/2/forecast?span=hourly&hours=5",
        ] {
            let (status, _, body) = get(&h, "backyard.test", path, &[]).await;
            assert_eq!(status, StatusCode::OK, "{path}: {body}");
            let mut errors = Vec::new();
            check(&doc, &forecast, &body, "$", &mut errors);
            assert!(errors.is_empty(), "{path}:\n  {}", errors.join("\n  "));
        }
        let path = "/data/v2/stations/2/forecast?fields=date,pop";
        let (_, _, body) = get(&h, "backyard.test", path, &[]).await;
        let mut errors = Vec::new();
        check(&doc, &forecast, &body, "$", &mut errors);
        assert!(!errors.is_empty(), "{path} passed as a whole forecast");
    }

    #[tokio::test]
    async fn a_matching_etag_is_the_documented_304() {
        let h = world().handlers();
        let (_, headers, _) = get(&h, "backyard.test", "/data/v2/metrics", &[]).await;
        let etag = headers[axum::http::header::ETAG].to_str().expect("ascii");
        let (status, _, _) = get(
            &h,
            "backyard.test",
            "/data/v2/metrics",
            &[(axum::http::header::IF_NONE_MATCH, etag)],
        )
        .await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert!(doc()["paths"]["/data/v2/metrics"]["get"]["responses"]["304"].is_object());
    }

    /// The documented path a request is for.
    fn template(doc: &Value, path: &str) -> String {
        let path = path.split('?').next().expect("a path");
        let parts: Vec<&str> = path.split('/').collect();
        doc["paths"]
            .as_object()
            .expect("paths")
            .keys()
            .find(|t| {
                let ts: Vec<&str> = t.split('/').collect();
                ts.len() == parts.len()
                    && ts
                        .iter()
                        .zip(&parts)
                        .all(|(t, p)| t == p || t.starts_with('{'))
            })
            .unwrap_or_else(|| panic!("{path} is not a documented path"))
            .clone()
    }

    fn resolve<'a>(doc: &'a Value, schema: &'a Value) -> &'a Value {
        match schema.get("$ref").and_then(Value::as_str) {
            Some(r) => doc
                .pointer(r.trim_start_matches('#'))
                .unwrap_or_else(|| panic!("{r} does not resolve")),
            None => schema,
        }
    }

    /// The JSON Schema subset utoipa writes: `$ref`, `allOf`, `oneOf`, `anyOf`, `type` (one or a
    /// list), `enum`, `properties`/`required`/`additionalProperties` and `items`. An
    /// object's keys must each be documented, so an undocumented field fails too.
    fn check(doc: &Value, schema: &Value, v: &Value, at: &str, errors: &mut Vec<String>) {
        let schema = resolve(doc, schema);
        if let Some(variants) = schema.get("oneOf").and_then(Value::as_array) {
            let passing = variants
                .iter()
                .filter(|s| {
                    let mut e = Vec::new();
                    check(doc, s, v, at, &mut e);
                    e.is_empty()
                })
                .count();
            if passing != 1 {
                errors.push(format!("{at}: {passing} of oneOf match {v}"));
            }
            return;
        }
        if let Some(variants) = schema.get("anyOf").and_then(Value::as_array) {
            let passing = variants.iter().any(|s| {
                let mut e = Vec::new();
                check(doc, s, v, at, &mut e);
                e.is_empty()
            });
            if !passing {
                errors.push(format!("{at}: none of anyOf match {v}"));
            }
            return;
        }
        if let Some(parts) = schema.get("allOf").and_then(Value::as_array) {
            // One object, so each part's properties count as documented for the others.
            let mut merged = json!({"type": "object", "properties": {}, "required": []});
            for part in parts {
                let part = resolve(doc, part);
                for (k, p) in part["properties"].as_object().into_iter().flatten() {
                    merged["properties"][k] = p.clone();
                }
                for r in part["required"].as_array().into_iter().flatten() {
                    merged["required"]
                        .as_array_mut()
                        .expect("a list")
                        .push(r.clone());
                }
            }
            return check(doc, &merged, v, at, errors);
        }
        if let Some(values) = schema.get("enum").and_then(Value::as_array) {
            if !values.contains(v) {
                errors.push(format!("{at}: {v} is not one of the enum"));
            }
        }
        let types: Vec<&str> = match schema.get("type") {
            Some(Value::String(t)) => vec![t.as_str()],
            Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let fits = |t: &&str| match *t {
            "null" => v.is_null(),
            "boolean" => v.is_boolean(),
            "string" => v.is_string(),
            "number" => v.is_number(),
            "integer" => v.is_i64() || v.is_u64(),
            "array" => v.is_array(),
            "object" => v.is_object(),
            other => panic!("`{other}` is not a JSON Schema type"),
        };
        if !types.is_empty() && !types.iter().any(fits) {
            errors.push(format!("{at}: {v} is not {types:?}"));
            return;
        }
        if let Some(items) = v.as_array() {
            let item = schema.get("items").expect("an array schema has items");
            for (i, x) in items.iter().enumerate() {
                check(doc, item, x, &format!("{at}[{i}]"), errors);
            }
        }
        if let Some(object) = v.as_object() {
            let properties = schema.get("properties").and_then(Value::as_object);
            for r in schema["required"].as_array().into_iter().flatten() {
                let r = r.as_str().expect("a name");
                if !object.contains_key(r) {
                    errors.push(format!("{at}: `{r}` is required and missing"));
                }
            }
            for (k, x) in object {
                let at = format!("{at}.{k}");
                match (
                    properties.and_then(|p| p.get(k)),
                    schema.get("additionalProperties"),
                ) {
                    (Some(p), _) => check(doc, p, x, &at, errors),
                    (None, Some(extra)) if extra.is_object() => check(doc, extra, x, &at, errors),
                    _ => errors.push(format!("{at}: not in the document")),
                }
            }
        }
    }
}
