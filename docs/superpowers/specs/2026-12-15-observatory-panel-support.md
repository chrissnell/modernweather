# Data API v2 changes for the Blue Aspen Observatory panel

## Why

The Blue Aspen Observatory panel (ESP32-S3, Rust on esp-idf) has a ModernWeather screen that
still uses the legacy API: `/stationinfo` once a day, `/latest` every 3 s, `/snow` every 60 s
and `/forecast/240` every 30 min. The 3 s `/latest` poll is about 95% of its requests, and the
raw forecast it parses needs a 48 KB response buffer.

The panel is moving to v2, with a Server-Sent Events stream for live readings and the 3 s HTTP
poll as the fallback. v2 covers most of what it needs already. This spec is
the gap.

Changes, in the order the panel needs them:

1. `GET /data/v2/site`: one bootstrap call that replaces `/stationinfo`.
2. A local `date` on forecast periods.
3. Two `/readings` options that shrink the live response.
4. Forecast `days=` and `fields=`.
5. `GET /data/v2/readings/stream`: live readings as Server-Sent Events.

Nothing here changes the legacy API or the Home Assistant output's current behaviour.

## 1. `GET /data/v2/site`

What the website is, which of its stations plays which role, and how to reach its live feed.

```json
{
  "title": "Backyard Weather",
  "location": { "latitude": 39.74, "longitude": -104.99, "altitude": 5279 },
  "timezone": "America/Denver",
  "utc_offset_minutes": -420,
  "stations": { "weather": 2, "snow": 5, "air_quality": 7 },
  "radar": { "enabled": true, "token": "…" },
  "units": { "altitude": "ft" }
}
```

- **`stations`**: resolved the way `mw-api-legacy/src/stationinfo.rs` resolves them, as
  station ids. `weather` is the website's `primary_station`. `snow` is `snow_station`, and
  only when `snow_enabled`. `air_quality` is `air_quality_station`, and only when
  `air_quality_enabled`. A role with no station is `null`.
- **`location`**: the primary station's, as `/stationinfo` does. It is `null` when unset, and
  then `units` is left out, the same as on `/stations`.
- **`utc_offset_minutes`**: the offset in effect now for `timezone`, or `null` without a time
  zone. The panel cannot resolve IANA names, and refetches `/data/v2/site` hourly with
  `If-None-Match` so a daylight-saving change is picked up within the hour.
- **`radar`**: `website.radar_enabled` and `website.radar_token`, the same values and
  exposure as `/stationinfo` today.
- **Portal**: a portal has no primary station. `stations` holds `null` for every role, and the
  client uses `/data/v2/stations`.
- **Caching**: `ETag`, kept for 15 s, like `/stations`.
- **gRPC**: `GetSite`, the same message.

## 2. Local `date` on forecast periods

`forecast.rs` converts the provider's `dateTimeISO` (`2026-10-30T00:00:00-06:00`) to UTC, which
loses the local calendar date. A daily period then lands on the wrong day east of UTC, and
near midnight west of it. Add the date as the provider wrote it:

```json
{ "date": "2026-10-30", "time": "2026-10-30T06:00:00Z", "high_temp": 46, … }
```

- `date`: the first ten characters of `dateTimeISO`, validated as a date, or `null`.
- On hourly periods too. It costs nothing, and it gives the local day of each hour.
- Add `date` to the generated OpenAPI document and the `Period` proto message.

## 3. Smaller `/readings` and `/reading`

The panel fetches the weather, snow and air-quality stations together every 3 s when the stream is
unavailable:

```
/data/v2/readings?stations=2,5,7&metrics=out_temp,…,snow_depth,snow_24h,pm25
```

- **Metrics a station does not report are already left out.** `values()` skips any stored
  metric the reading does not carry, and a derived metric whose inputs it does not carry, so a
  `metrics=` list across three stations gives each station only its own keys. No change; add a
  three-station test. "Reports" means *this reading carries it*: a sensor that misses one
  reading drops its key for that reading. A stored metric is never `null`; only a derived one
  can be. The panel treats a missing key as "no value".
- **`units_map=false`** drops the `units` object. The unit codes are already fixed by the
  request's unit parameters, so a client that sent them does not need them echoed back on
  every poll. The default stays `true`.
- **ETag**: no change. `reply::json` hashes the body bytes into the ETag, so answers with and
  without `units_map` already differ.

## 4. Forecast `days=` and `fields=`

```
/data/v2/stations/2/forecast?days=7&fields=date,high_temp,low_temp,pop,weather_code
```

- `days` (daily) or `hours` (hourly): keep the first N periods. 400 when it is out of range.
- `fields`: keep only these period fields, and narrow `units` to match. An unknown name is a
  400 that lists the valid ones, in the same style as `metrics=`. JSON only; gRPC is unchanged.
- The limits: daily holds 10 periods and hourly 24.
- The panel reads 7 days and 5 fields. This lets it drop its forecast buffer from 48 KB to
  about 4 KB.

## 5. `GET /data/v2/readings/stream`

Every reading as it arrives, as Server-Sent Events. This is the gRPC `WatchReadings` feed
(`mw-api-data/src/grpc/watch.rs`) written as JSON instead of protobuf. The setup (resolve the
stations, subscribe to each one's snapshot) and the step (next snapshot change, then
`reading::from_snapshot` and `reading::body`) move to a module both use. Nothing outside
`mw-api-data` changes, and the MQTT output is untouched.

```
GET /data/v2/readings/stream?stations=2,5,7&metrics=out_temp,…,snow_depth,snow_24h,pm25&units_map=false
Accept: text/event-stream
```

```
data: {"station":2,"time":"2026-12-15T17:05:02Z","values":{"out_temp":28.4,"wind_speed":6,…}}

: keepalive

```

- **Parameters**: the same as `/readings`: `stations=`, `metrics=`, the unit parameters and
  `units_map=` (section 3). Stations are resolved before the stream starts, so an unknown or
  out-of-scope station is the usual JSON 404 and no stream.
- **Events**: each station's current reading first, then one event per new reading, with no
  interval, batching or throttling. One `data:` line per event, holding one v2 reading object,
  the shape of one element of `/readings`. No `event:` or `id:` fields.
- **Event size**: one reading, well under a few KB. The panel reads line by line into a
  fixed buffer.
- **A silent station sends nothing.** The snapshot is written only when a reading arrives
  (`snapshot:latest`) and once at startup (`snapshot:warm`), and the watch fires only on a
  write, so a quiet station never repeats its last reading. A station's age is its `time`.
- **Slow clients**: the watch keeps only the newest snapshot, so a client that falls behind
  skips to the newest reading. Readings come from `snapshot:latest`, whose `OnReading` policy
  is `Latest`, so readings that arrive faster than it runs are merged into the newest one.
  At a station's normal rate (about every 2.5 s) that does not happen.
- **Keepalive**: a `: keepalive` comment line whenever 15 s pass with nothing sent. 15 s is a
  ceiling, not a target: the panel treats about 35 s of silence as a dead connection. A
  write to a client that vanished without closing does not fail by itself: TCP retransmits
  for about 15 minutes first. So `mw_http` sets, on every listening socket, keepalive (after
  60 s idle, every 15 s) and on Linux `TCP_USER_TIMEOUT` of 60 s, which accepted connections
  inherit. The keepalive comment is unacknowledged within 15 s of the client vanishing, the
  kernel drops the connection a minute later, and the next write fails: about a minute and a
  half in all (amendment A-PANEL-1).
- **Sent at once**: each event and keepalive is flushed as it is written. Headers:
  `Content-Type: text/event-stream`, `Cache-Control: no-cache`, `X-Accel-Buffering: no`.
  Compression already skips it: `mw_http`'s `CompressionLayer` uses `tower_http`'s default
  predicate, which never compresses `text/event-stream`. Add a test that a stream requested
  with `Accept-Encoding: gzip` comes back uncompressed, so this cannot change unnoticed.
- **HTTP/1.1**: a chunked HTTP/1.1 response. esp-idf's client does not speak HTTP/2.
- **Ending**: the stream ends when the component stops. A change to the data API's
  configuration (websites, including station roles and units, or stations) changes its
  `ConfigDigest`, which restarts it, the same way `WatchReadings` ends with `UNAVAILABLE`.
  The panel reconnects with backoff, polls `/readings` every 3 s meanwhile, and refetches
  `/data/v2/site` when it reconnects.
- **Connection limit**: at most 256 open streams per website (panels and, later, website visitors together). One more is `503` with
  `Retry-After: 30` and a JSON error, before any stream starts. The limit is per website, not
  per client address: behind a reverse proxy or Cloudflare every client arrives from the
  proxy's address, and there is no trusted-proxy setting to recover the real one. A panel
  stuck reconnecting holds one stream at a time, because each reconnect follows the old
  connection's failure, and a connection that died without closing is dropped within about
  a minute and a half (see Keepalive).
- **Caching**: none. No `ETag`.
- **The website, later**: the weather website may move from its 3.5 s poll to this stream in a
  separate change: `EventSource`, closed while the tab is hidden, falling back to the poll on
  any failure including a `503`. That is why the limit is 256 rather than sized for panels
  alone. Not part of this work. No compression, for the website either: it would need a
  flush after every event to keep events immediate, and the saving on a few hundred bytes per
  event is small.
- **OpenAPI**: document the endpoint, its parameters and the event format.

## Out of scope

- The legacy API and the MQTT output, including its Home Assistant `state` and discovery
  messages. An MQTT per-reading topic was considered and dropped: the MQTT output computes
  derived values its own way for Home Assistant's interval, so a v2-shaped topic would need a
  third copy of that logic or the reading code moved below the `surface` layer. The output is
  also not tied to a website, so it has no single set of units, and the broker address it uses
  is often one the panel cannot reach.
- Moon phase: the panel reads it from `/almanac` hourly, so nothing changes there.
- WebSocket streams.

## Tests

- `/data/v2/site`: a website with all three roles; a website with snow off; a portal; no location.
  Compare against golden JSON.
- Forecast: `date` survives a negative and a positive offset. `days`/`hours` and `fields`,
  including the 400s, and `fields` narrowing `units`.
- `/readings`: across three stations, a metric one station does not report is absent from
  that station's entry. With `units_map=false`, the `units` object is gone and the ETag
  differs.
- Stream: the current reading arrives first for each station; a published snapshot arrives as
  one `data:` line; a station with no new snapshot sends nothing; a keepalive arrives within
  15 s of silence (with paused time); `Accept-Encoding: gzip` gets an uncompressed stream with
  the three headers; an out-of-scope station is a JSON 404; the 257th stream on a website is
  `503`; stopping the component ends the stream.
