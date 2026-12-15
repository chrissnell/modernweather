# Weather data API v2

Date: 2026-12-14. Status: built (branch `feat/data-api-v2`). Where the build differs from
this design, the text below says so under **As built**; the plan
(`docs/superpowers/plans/2026-12-14-data-api-v2.md`, "Spec discrepancies") gives the reasons.
User documentation: `docs/data-api-v2.md`.

## Problem

Everything a website, the portal or the iOS app reads comes through the legacy API
(`contract/legacy-v1.json`), which was copied byte for byte from the Go daemon and is frozen.
It has four faults that cannot be fixed in place:

1. **Fixed units.** Values are US units, chosen by nobody. A website cannot show °C.
2. **Inconsistent units.** `snowdepth` is millimetres on `/latest` and inches on `/snow` and
   `/span`. Nothing in a response says which.
3. **Endpoints by station kind.** Weather comes from `/latest`, snow from `/snow`. A client has
   to know what kind of station it is talking to before it can ask, which is why the portal
   drops snow gauges outright (`portal-data-service.js:22`).
4. **Ambiguous values.** A missing sensor is written as `0` or the key is dropped, so "0°"
   and "no thermometer" look the same. Keys are run-together names (`otemp`, `winds`) that
   match nothing else in the system.

v2 is a new, separate API that fixes all four. The legacy API stays exactly as it is until
the iOS app has moved.

## Principles

- **A station has readings, not a kind.** One reading endpoint returns whatever the station
  measures. A snow gauge's reading has snow values; a weather station's has weather values;
  a station with both returns both.
- **The client chooses units, the server converts.** Conversion lives in one place, driven
  by the metric registry. No client does arithmetic.
- **Every response says its units.** A value is never in a unit the client has to guess.
- **Names come from the registry.** A value's key in v2 is its registry key (`out_temp`),
  the same name the management UI, MQTT and the database already use.
- **`null` means no value.** A key is present when the station reports that metric; its
  value is `null` when there is no current reading. No zero-fill, no dropped keys.
- **Plain JSON, ISO times.** Timestamps are RFC 3339 strings in UTC. No epoch milliseconds,
  no msgpack (the iOS app does not use it).
- **One API, two ways in.** JSON over HTTP and gRPC serve the same resources, the same unit
  choices and the same names, from one query layer. Neither is a translation of the other.

## Where it lives

```
/data/v2/...
```

The gRPC service is `modernweather.data.v2.WeatherData`, on the same listener (see
[gRPC](#grpc)).

`/api/v1` is the management API, and it already has `/api/v1/stations`. A weather API at
`/api/v2/stations` would read as the next version of the management API, which it is not.
`/data/v2` says what it serves, and its version follows on from the legacy contract (v1),
not from the management API. The two version independently.

## Resources

| Endpoint | Returns |
|---|---|
| `GET /data/v2/stations` | The stations this website serves |
| `GET /data/v2/stations/{station}` | One station |
| `GET /data/v2/stations/{station}/reading` | Its latest reading |
| `GET /data/v2/stations/{station}/history` | Its readings over a time range |
| `GET /data/v2/stations/{station}/forecast` | Its forecast |
| `GET /data/v2/stations/{station}/alerts` | Active weather alerts for its location |
| `GET /data/v2/stations/{station}/almanac` | Sun, moon and records for its location |
| `GET /data/v2/readings` | Latest readings for several stations in one request |
| `GET /data/v2/metrics` | The catalogue: every metric's label, unit and precision |

`{station}` is the station's numeric id (`/data/v2/stations/2`): the `stations.id` column
`/stationinfo` and `?station_id=` already use. An id never changes, so a link or a bookmark
survives renaming the station; a name is for people and can be edited freely. There is no
lookup by name or by key.

**Today an id can be handed out twice.** `stations.id` is `INTEGER PRIMARY KEY` without
`AUTOINCREMENT` (`migrations/config/20261102230000_config_schema_initial.sql:213`), so SQLite
reuses the highest id if that station is deleted, and an old link would then show a
different station. v2 needs ids that are never reused: the config schema changes to
`AUTOINCREMENT`, which SQLite only allows by rebuilding the table.

### Which stations a request can see

The server already resolves each request's host to a website. That decides scope:

- A **station website** serves the stations it names: its primary station, its snow
  station and its air-quality station (`primary_station`, `snow_station`,
  `air_quality_station` in `mw-api-legacy/src/config.rs`).
- A **portal** serves every station that has a location, disabled ones included with
  `enabled: false`, as `/api/stations` does now.
- A station outside the website's scope is `404`, exactly as if it did not exist.

This is stricter than the legacy API, where `/latest?station_id=N` answers for any station
from any website. The portal is the only page that reads stations beyond its own, and it
keeps them.

## Units

### Choosing

A request picks units with `units`, naming one of these presets:

| `units=` | Temperature | Wind | Pressure | Rain | Snow | Distance |
|---|---|---|---|---|---|---|
| `us` | °F | mph | inHg | in | in | mi |
| `metric` | °C | km/h | hPa | mm | cm | km |
| `uk` | °C | mph | hPa | mm | cm | mi |
| `canada` | °C | km/h | kPa | mm | cm | km |
| `metric_ms` | °C | m/s | hPa | mm | cm | km |

`metric_ms` is metric with wind in metres per second, which is what most of continental
Europe and Scandinavia read.

Any quantity can be overridden on top of a preset:

```
?units=metric&speed=kn&pressure=mmHg
```

| Quantity | Accepts | Covers |
|---|---|---|
| `temperature` | `degF`, `degC` | every temperature, wind chill, heat index; growing degree days as °F-days or °C-days |
| `speed` | `mph`, `km/h`, `m/s`, `kn` | wind speed and gust |
| `pressure` | `inHg`, `hPa`, `kPa`, `mmHg` | barometer |
| `rain` | `in`, `mm` | rain totals, evapotranspiration, and rain rate as in/h or mm/h |
| `snow` | `in`, `cm`, `mm` | snow depth and snow totals |
| `distance` | `mi`, `km` | lightning distance |

`hPa` and millibars are the same number; the label is `hPa`.

With no `units`, the request gets **the website's own setting**. Each website gains a unit
preference in the management UI: pick a preset, and optionally change any of the six
quantities. That is how a website picks its units: its pages never pass `units` and get what
the owner chose. Overrides with no preset start from the website's setting, so
`?speed=kn` on a metric website gives metric with knots.

Units with no alternative (%, W/m², J/m², AQI, µg/m³, ppm, centibars, V, degrees of
direction) are the same in every preset. The snow gauge's raw `snow_distance` (sensor to
surface) stays in millimetres: it is a sensor diagnostic, not a snow amount.

### Reporting

Every response that carries values has a `units` object, keyed by metric, giving each
value's unit code:

```json
"units": { "out_temp": "degC", "wind_speed": "km/h", "snow_depth": "cm" }
```

Codes are stable identifiers. Labels for display (`°C`) come from `/data/v2/metrics`, so a
reading is not padded with the same label on every request.

### Conversion

**The quantity belongs to the metric, not the unit.** The registry's `in` is used by rain
totals *and* evapotranspiration, and its `mm` by snow depth *and* the gauge's raw sensor
distance, so a unit cannot say which choice applies to it. Each `[[metric]]` gains a
`quantity` (`out_temp` → `temperature`, `day_et` → `rain`, `snow_distance` → none), and
each `[[unit]]` gains the units it can convert to:

```toml
[[unit]]
name = "degF"
label = "°F"
range = [-80.0, 150.0]

[[unit]]
name = "degC"
label = "°C"
converts_from = "degF"      # the stored unit
scale = 0.5555555556
offset = -17.7777777778
```

Growing degree days convert with the same scale and **no** offset, because they are a
temperature difference, not a temperature; they get their own pair (`degree_days` and
`degree_days_c`) for that reason.

Storage does not change: values stay in the registry's stored units (°F, mph, inHg, inches,
and millimetres for snow depth), and v2 converts when it writes the response. `cargo xtask
codegen` emits the conversion table, so a new metric with an existing unit converts with no
extra code. Rounding is per metric (`decimals`, new in the registry) and is applied after
conversion.

**As built:** a unit can be chosen by a code different from its name (`mm_per_hour` is chosen
by `rain=mm`), so units carry `choice` and a protobuf `number` too, and quantities are a
`[[quantity]]` table. Rounding uses a metric's own `decimals`, else the served unit's; no
metric sets its own, and derived metrics never do.

## Shapes

### Station

```json
{
  "id": 2,
  "name": "Backyard",
  "location": { "latitude": 39.74, "longitude": -104.99, "altitude": 5279 },
  "timezone": "America/Denver",
  "enabled": true,
  "status": "online",
  "last_reading": "2026-12-14T17:05:00Z",
  "metrics": ["out_temp", "out_humidity", "wind_speed", "day_rain", "..."],
  "website": { "title": "Backyard Weather", "url": "https://backyard.example.com" }
}
```

- `altitude` is the station's `altitude_m`, in feet for `us` and metres otherwise, and
  listed in `units` like any value.
- `timezone` is `null` for a station with none set (the column is nullable).
- `status` is `online`, `stale` or `offline`, computed by the server so every client agrees
  on what "stale" means. **This is new**; nothing computes it today. `online` is a reading
  within 10 minutes, the window `/latest` already uses for "current" (W1 Decision 15);
  `stale` is a reading within 24 hours; `offline` is anything older, or none.
- `metrics` lists what this station reports. It is what a client uses to decide which
  tiles to draw, and the portal uses it to show a snow gauge on the Snow tab only.
- `website` appears only when the station has its own website with an address.
- `location` is `null` for a station with none.

### Reading

```json
{
  "station": 2,
  "time": "2026-12-14T17:05:00Z",
  "units": { "out_temp": "degC", "wind_speed": "km/h", "snow_depth": "cm", "snow_24h": "cm" },
  "values": {
    "out_temp": -2.4,
    "wind_speed": 11,
    "wind_dir": 248,
    "snow_depth": 31.2,
    "snow_24h": 4.1,
    "day_rain": null
  }
}
```

`values` is flat, keyed by metric. It holds both what the station measured and **values
the server derives**, so a client never computes one itself. A client cannot tell, and need
not care, which values came from a sensor.

None of the derived values is a registry metric today, and they come from three places:

| Derived value | Where it is computed today |
|---|---|
| Wind gust; rain today, and in the last 24, 48 and 72 hours; storm rain | `/latest`'s render, from windows over stored buckets (`mw-api-legacy/src/render.rs:266`) |
| Snow today, last 24 and 72 hours, storm, season | The snow totals (`mw-api-legacy/src/snow.rs`, `snow_totals_cache`) |
| Dew point, feels-like | **In the browser** (`weather-data-service.js:153-158`); the server has no copy |

Each gets a registry entry marked `derived = true`, with a key, label, quantity and field
number like any metric, but **no column, SQL type or levels**: codegen leaves it out of the
observations table and the summary tables, so adding one changes nothing in TimescaleDB.
Its computation moves behind one interface the v2 reading calls.
Dew point and feels-like are new server code, ported from the website's JavaScript.

**As built:** 17 derived metrics, fields 222–238: the ones above plus `snow_depth_corrected`
(the dip-erased depth), `snowfall_rate`, and `aqi_pm25`/`aqi_pm10` (the US AQI computed from
the particulates when the station does not send one). The derived metrics with stored inputs
(`dew_point`, `feels_like`, `aqi_pm25`, `aqi_pm10`) and `snow_depth_corrected` have a history,
`mean` only; the rain and snow totals do not.
"Rain today" is the derived `rain_today`, rain since the station's local midnight, as `/latest`'s `dayrain` is today. The station's own `day_rain` is still served when the station sends one; the Campbell driver does not.

`?metrics=out_temp,wind_speed` narrows `values` to those keys.

### Several readings

`GET /data/v2/readings` returns the latest reading of every station in scope;
`?stations=2,5` narrows it.

```json
{ "readings": [ { "station": 2, "time": "...", "units": {...}, "values": {...} }, ... ] }
```

Each element has the same shape as a single reading. This replaces the portal's one request
per station.

### History

```
GET /data/v2/stations/2/history?from=2026-12-13T00:00Z&to=2026-12-14T00:00Z&step=1h&metrics=out_temp,day_rain
```

```json
{
  "station": 2,
  "from": "2026-12-13T00:00:00Z",
  "to": "2026-12-14T00:00:00Z",
  "step": "1h",
  "units": { "out_temp": "degC", "day_rain": "mm" },
  "time": ["2026-12-13T00:00:00Z", "2026-12-13T01:00:00Z", "..."],
  "series": {
    "out_temp": { "mean": [-1.2, -1.5, "..."], "min": [...], "max": [...] },
    "day_rain": { "max": [0, 0, "..."] }
  }
}
```

- **Columnar**: one `time` array and one array per metric and aggregate, the same length,
  with `null` for an empty bucket. This is what a chart library takes as-is, and it is a
  fraction of the size of an array of objects.
- `from` defaults to 24 hours before `to`; `to` defaults to now. `?range=7d` is shorthand
  for `from = to - 7d`.
- **`from` is included, `to` is not.** Two back-to-back requests never return the same
  bucket twice.
- Each metric's aggregates are the ones the registry stores for it. `?aggregates=mean`
  narrows them.
- **As built:** `from` is floored and `to` ceiled onto the step grid; at most 10,000 points.

#### Which table a request reads

The server picks the summary table from how long the range is, the way the Go version and
the legacy `/span` do (`span.rs:355`), so a 3-hour chart reads 1-minute buckets and a
1-year chart reads daily ones:

| Range | Table | Bucket |
|---|---|---|
| up to 6 hours | `observations_1m` | 1 minute |
| up to 2 days | `observations_5m` | 5 minutes |
| up to 14 days | `observations_1h` | 1 hour |
| longer | `observations_1d` | 1 day (UTC) |

**One addition, because v2 takes any `from`.** Legacy `/span` only looks back from now, so
its chosen table always still holds the range. v2 can be asked for 3 hours last month, and
the 1-minute table only keeps 7 days. When the chosen table no longer holds the start of
the range, the server moves to the next coarser table that does:

| Table | Kept for (unchanged) |
|---|---|
| `observations_1m` | 7 days |
| `observations_5m` | 14 days |
| `observations_1h` | 90 days |
| `observations_1d` | forever |

Retention policies do not change. The response's `step` says which bucket size was used.

**`step` is optional, for coarser points than the table gives.** Each table keeps a sum and
a count for every averaged value, not only the average
(`generated/sql/060_observations_1d.sql`), so buckets merge exactly: the mean of merged
buckets is the sum of their sums over the sum of their counts; min, max and total merge as
you would expect; wind direction keeps summed sines and cosines, so its circular mean
merges too. So `step=15m` on a 2-day range reads the 5-minute table and merges threes, and
`step=7d` on a year reads the daily table and merges sevens. A step must be a whole multiple
of the chosen table's bucket; a finer step than the table holds is `400`, with a message
naming the finest step that would work: *"1-minute readings are kept for 7 days. Use
step=1h for this range."*

Days are UTC days, as they are in `observations_1d` and on today's charts. A station's local
day would need daily buckets built from hourly ones, and the hourly table is only kept for
90 days, so v2 does not offer it.

#### The newest buckets

Every summary table is `materialized_only` (it serves only what its refresh job has
written) and the refresh jobs run every 1 to 30 minutes (`migrations/20261102042200_…sql:83`).
So the newest bucket of any table is missing or incomplete until its job runs. The legacy
`/span` already handles this: it reads the finished buckets from the table and computes the
last, unfinished one from finer data (the "prefix" and the "tail", `span.rs:1-10`, D-54 and
D-55). v2 history does the same, so the newest point on a chart is always current.

#### What the store has to add

The store cannot answer a v2 history request today:

| Store query | What it does | Why v2 cannot use it as is |
|---|---|---|
| `span` | Buckets at one level from `since` up to now, finished averages | No end time, so no range in the past; finished averages cannot be merged into larger steps |
| `buckets` | Buckets with sums and counts, which can be merged | 1-minute level only, no end time |

v2 adds one query: buckets at any level, over `[from, until)`, with sums and counts, plus
the unfinished tail when the range reaches now. The legacy `span` keeps working unchanged.

### Forecast, alerts, almanac

Same conventions: `units`, ISO times, registry keys, `null` for no value. Their content is
what `/forecast/{span}`, `/alerts` and `/almanac` already carry, reshaped to those rules;
the detailed shapes are part of the implementation plan.

### Catalogue

```json
{
  "units": { "degC": { "label": "°C", "quantities": ["temperature"] }, "...": {} },
  "metrics": {
    "out_temp": { "label": "Temperature", "quantity": "temperature", "aggregates": ["mean", "min", "max"] },
    "snow_24h": { "label": "Snow, last 24 hours", "quantity": "snow", "derived": true }
  }
}
```

**As built:** a unit lists `quantities` (a list: `mm` is rain and snow); a metric shows
`decimals` only when it has its own, which none does today.

Generated from the registry; it changes only when the software does, so it is served with a
long cache lifetime.

## gRPC

The same API as a gRPC service, for native apps. It serves the resources above, takes the
same unit choices, and answers from the same query layer, so a reading is the same reading
whichever way it was asked for.

It is mounted on the shared listener beside the existing inbound `WeatherV1` service, and
the request's `:authority` resolves to a website exactly as an HTTP `Host` does (the
listener's host lookup reads the URI authority first, `mw-http/src/host.rs:45`): the same
scope, the same default units.

### Service

```proto
syntax = "proto3";
package modernweather.data.v2;

import "google/protobuf/timestamp.proto";

service WeatherData {
  rpc ListStations(ListStationsRequest)   returns (ListStationsResponse);
  rpc GetStation(GetStationRequest)       returns (Station);
  rpc GetReading(GetReadingRequest)       returns (Reading);
  rpc GetReadings(GetReadingsRequest)     returns (GetReadingsResponse);
  rpc GetHistory(GetHistoryRequest)       returns (History);
  rpc GetForecast(GetForecastRequest)     returns (Forecast);
  rpc GetAlerts(GetAlertsRequest)         returns (GetAlertsResponse);
  rpc GetAlmanac(GetAlmanacRequest)       returns (Almanac);
  rpc GetCatalog(GetCatalogRequest)       returns (Catalog);

  // The current reading of each station at once, then every new one as it arrives.
  rpc WatchReadings(WatchReadingsRequest) returns (stream Reading);
}
```

One RPC per HTTP endpoint, with the same name, plus `WatchReadings`: a live feed is what
gRPC does best, and it is what an app showing current conditions wants instead of polling.

### Units

```proto
message UnitChoice {
  UnitPreset preset = 1;              // UNIT_PRESET_UNSPECIFIED: the website's setting
  optional Unit temperature = 2;
  optional Unit speed = 3;
  optional Unit pressure = 4;
  optional Unit rain = 5;
  optional Unit snow = 6;
  optional Unit distance = 7;
}

enum UnitPreset {
  UNIT_PRESET_UNSPECIFIED = 0;
  UNIT_PRESET_US = 1;
  UNIT_PRESET_METRIC = 2;
  UNIT_PRESET_UK = 3;
  UNIT_PRESET_CANADA = 4;
  UNIT_PRESET_METRIC_MS = 5;
}

enum Unit {
  UNIT_UNSPECIFIED = 0;
  UNIT_DEG_F = 1;
  UNIT_DEG_C = 2;
  UNIT_MPH = 3;
  UNIT_KM_PER_H = 4;
  // ... generated from the registry's [[unit]] table
}
```

Every request that returns values carries an optional `UnitChoice units`. Every response
carries `map<string, Unit> units`, keyed by metric, as JSON does. A unit that does not fit
the quantity (`speed = UNIT_DEG_C`) is `INVALID_ARGUMENT`.

### Values are typed fields

```proto
message Reading {
  int64 station = 1;
  google.protobuf.Timestamp time = 2;
  map<string, Unit> units = 3;
  Values values = 4;
}

// Generated from the registry. One optional field per metric, derived totals included.
message Values {
  optional float out_temp = 7;
  optional float out_humidity = 8;
  optional float wind_speed = 9;
  optional float snow_depth = 83;
  // ...
}
```

`Values` has one `optional` field per metric, named by its registry key and numbered with
the `field_number` the registry has already allocated for it, so numbers never collide or
get reused. A Swift client gets `reading.values.outTemp` with `hasOutTemp`, checked by the
compiler, rather than a string-keyed map. An unset field is JSON's `null`. Derived totals get
field numbers from the same allocation. **As built:** text metrics are `optional string` and
the timestamp metrics (including `date_utc`) `google.protobuf.Timestamp`.

### History

```proto
message History {
  int64 station = 1;
  google.protobuf.Timestamp from = 2;
  google.protobuf.Timestamp to = 3;
  Step step = 4;                       // the step used
  map<string, Unit> units = 5;
  repeated google.protobuf.Timestamp time = 6;
  map<string, Series> series = 7;      // keyed by metric
}

message Step {
  uint32 count = 1;                    // 15 in "15m"
  StepUnit unit = 2;
}

enum StepUnit {
  STEP_UNIT_UNSPECIFIED = 0;
  STEP_UNIT_MINUTE = 1;
  STEP_UNIT_HOUR = 2;
  STEP_UNIT_DAY = 3;                   // a UTC day
}

message Series {
  repeated float mean = 1;
  repeated float min = 2;
  repeated float max = 3;
  repeated float total = 4;
  repeated float circular_mean = 5;    // wind direction
  repeated uint32 missing = 6;         // indexes of empty buckets
}
```

The same lists as the JSON history. A protobuf list cannot hold an empty slot, so an empty
bucket's slot holds `0` and its index is listed in `missing`; a client checks that list
once, rather than every value carrying its own presence flag. A metric fills only the lists
for the aggregates the registry stores for it.

### Errors

Standard gRPC status codes, with the JSON error's `summary` as the status message:

| Code | When |
|---|---|
| `INVALID_ARGUMENT` | JSON's `400` |
| `NOT_FOUND` | JSON's `404` |
| `UNAVAILABLE` | JSON's `503` |

### Where the schema comes from

The `.proto` file is written by hand except for `Values` and `Unit`, which `cargo xtask
codegen` generates from the registry beside the existing `generated/proto/reading.proto`.
The file is published with the server so the iOS app generates its Swift types from it.

**As built:** `crates/mw-proto/proto/data_v2.proto` imports the generated
`generated/proto/data_v2_values.proto`; both are in each release archive's `proto/` folder.
The service lives in `mw-api-data`, not `mw-grpc` (a surface crate cannot depend on another).
`WatchReadings` spawns no tasks; it ends with `UNAVAILABLE` when the component stops.
Forecast periods carry the fields the forecast fetcher stores (no humidity or day/night
flag), and the almanac's moon has a `crescent_angle`.

## Errors

The management API's error body, so one client library handles both:

```json
{ "summary": "No station 7 on this website.", "detail": null }
```

| Status | When |
|---|---|
| `400` | A bad parameter: unknown unit, unknown metric, `from` after `to`, too many points |
| `404` | No such station in this website's scope, or a station id that is not a number |
| `503` | The database cannot be reached, or no website is set up |

## Caching

Every JSON response carries an `ETag` (a hash of the website, the resolved units and the
body), and a matching `If-None-Match` gets `304`.

- **As built:** readings (`/reading`, `/readings`) are `Cache-Control: no-cache`, not 15
  seconds: a client revalidates every time and gets `304` until a new reading arrives, so
  the station page's live values change as soon as the station reports.
- Station lists and single stations: `public, max-age=15`.
- History reuses the legacy `/span`'s approach: the finished part is cached for 60 seconds
  (server side) and the unfinished tail never is. A response reaching the tail is
  `no-cache`; one wholly in the past is `public, max-age=60`.
- Forecast, alerts and almanac: `public, max-age=60`. The catalogue: one day.
- The cache key includes the resolved units, so `?units=us` and `?units=metric` never
  serve each other's body.

## Not in v2.0

- **Pushed updates over HTTP.** gRPC has `WatchReadings` from the start. The JSON
  equivalent, `/data/v2/stations/{station}/stream` (server-sent events), comes later; it
  sends the reading shape above, so nothing changes for clients that adopt it.
- **Writes.** v2 is read-only. Configuration stays in the management API.
- **Retiring the legacy API.** It stays frozen and served until the iOS app reads v2.

## What changes, by part

| Part | Change |
|---|---|
| `metrics/registry.toml` + codegen | `quantity`, metric-system units with conversions, `decimals`, `derived` metrics for totals |
| Store / config | A unit preference on each website |
| Management API + UI | Edit that preference on the website page |
| New crate `mw-api-data` | The v2 query layer and its JSON handlers, mounted beside `mw-api-legacy` |
| `mw-api-data` (as built; the spec said `mw-grpc`) | The `WeatherData` service over that same query layer, including the live feed |
| Migrations (config) | `stations.id` becomes `AUTOINCREMENT`, so ids are never reused |
| Store (`mw-component::ReadingStore`) | A ranged, mergeable bucket query at any level |
| Derived values | Registry entries for gust, rain and snow totals, dew point, feels-like; dew point and feels-like ported from the website's JavaScript |
| `mw-proto` + codegen | `proto/data_v2.proto`, with `Values` and `Unit` generated into `generated/proto/data_v2_values.proto` |
| `mw-web` assets | The station page and portal read v2, and drop their hard-coded unit labels |

## Decided

- **Path:** `/data/v2`.
- **Units:** five presets (`us`, `metric`, `uk`, `canada`, `metric_ms`), with each quantity
  overridable.
- **msgpack:** dropped. The iOS app (`RemoteWeather-iOS`) requests only JSON, and the website does too.
- **gRPC:** a second way in to v2, not a port of the old Go read services.
- **History tables:** chosen by range length as the Go version did. No retention changes; days are UTC.

## Open questions

None yet.
