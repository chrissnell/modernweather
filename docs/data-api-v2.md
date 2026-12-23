# The weather data API (v2)

ModernWeather serves your stations' weather to anything that asks: your own website, a phone
app, a script, a home dashboard. This page explains how to ask.

There are two ways in, and they give the same answers:

- **JSON over HTTP**, at `/data/v2/...` on your website's address. Use this from a browser,
  a script or `curl`.
- **gRPC**, the service `modernweather.data.v2.WeatherData`. Use this from an app that
  already speaks gRPC.

Both can also send you each new reading the moment it arrives; see
[Live readings](#live-readings).

The older API (`/latest`, `/span/...`, `/snow`, and so on) is still there and has not
changed. v2 is separate and does not replace it yet.

Everything here is read-only. Settings are changed on the admin page, not through this API.

## The basics

- **Send the website's key.** The JSON API is off until you set a "JSON data API key" in the
  website's Features, and every request must then send it as `-H "X-API-Key: <key>"`; without
  it the answer is a plain `404`. The examples below read it from `$KEY`.
- **Which website you ask decides what you see.** A request to a station's own website
  sees that website's stations (its weather station, and its snow and air-quality stations
  if it has them). A request to a portal sees every station that has a location. Any other
  station answers `404`, as if it did not exist.
- **Stations are named by number.** `/data/v2/stations/2` is station 2. The number never
  changes, even if you rename the station, and a deleted station's number is never given
  to a new one. `GET /data/v2/stations` lists the numbers.
- **Every value has a unit, and the response says which.** Each response with values has a
  `units` object, keyed the same way as the values.
- **`null` means "no value".** A metric the station reports but has no current value for is
  `null`, never `0`.
- **Names are the metric names** used everywhere else in ModernWeather: `out_temp`,
  `out_humidity`, `wind_speed`, `snow_depth`. `GET /data/v2/metrics` lists them all.
- **Times are UTC**, written like `2026-12-14T17:05:00Z`.

The examples below use `backyard.example.com` as the website address. Use your own; on your
home network that is often something like `http://192.168.1.20:8080`.

### Start with `/data/v2/site`

If you are writing a small display or script for one website, ask this first. It tells you
which station is which, so you do not have to hard-code the numbers.

```sh
curl -H "X-API-Key: $KEY" https://backyard.example.com/data/v2/site
```

```json
{
  "title": "Backyard Weather",
  "location": { "latitude": 39.74, "longitude": -104.99, "altitude": 5279 },
  "timezone": "America/Denver",
  "utc_offset_minutes": -420,
  "stations": { "weather": 2, "snow": 5, "air_quality": 7 },
  "radar": { "enabled": true, "token": "..." },
  "about_html": "<p>A Davis Vantage Pro2 on the shed roof.</p>",
  "units": { "altitude": "ft" }
}
```

- `stations` says which station plays each part on the website:
  - `weather` is the website's main weather station;
  - `snow` is its snow gauge, when the website shows snow;
  - `air_quality` is its air-quality station, when the website shows air quality.

  A part the website does not have is `null`. Use these numbers in the other requests,
  such as `/data/v2/stations/2/reading`.
- `location` and `timezone` are the main weather station's, and `null` when not set.
  `units` is left out when there is no location.
- `utc_offset_minutes` is how far the local time is from UTC right now: `-420` is 7 hours
  behind. It changes with daylight saving time, so ask again now and then (once an hour is
  plenty). It is `null` when there is no time zone.
- `radar` is the website's radar setting. The token is not a secret: the website's own
  pages send it to every visitor.
- `about_html` is the "about this station" text from the admin UI. It is HTML, so show it
  as HTML or strip the tags. It is an empty string when none is set.
- On a portal, every part in `stations` is `null`. Use `GET /data/v2/stations` there instead.

## Units

### Picking units

With no unit settings in the request, you get the website's own choice. That is set on the
website's page in the admin UI, under **Units**. Until you change it, every website uses US
units, as before.

To ask for other units, add `units=` with one of these presets:

| `units=` | Temperature | Wind | Pressure | Rain | Snow | Distance |
|---|---|---|---|---|---|---|
| `us` | °F | mph | inHg | in | in | mi |
| `metric` | °C | km/h | hPa | mm | cm | km |
| `uk` | °C | mph | hPa | mm | cm | mi |
| `canada` | °C | km/h | kPa | mm | cm | km |
| `metric_ms` | °C | m/s | hPa | mm | cm | km |

You can change any one kind of measurement on top of that:

```
?units=metric&speed=kn&pressure=mmHg
```

| Parameter | Choices | What it changes |
|---|---|---|
| `temperature` | `degF`, `degC` | every temperature, dew point, feels-like; growing degree days |
| `speed` | `mph`, `km/h`, `m/s`, `kn` | wind speed and gust |
| `pressure` | `inHg`, `hPa`, `kPa`, `mmHg` | barometer |
| `rain` | `in`, `mm` | rain amounts, evapotranspiration, rain rate (as in/h or mm/h) |
| `snow` | `in`, `cm`, `mm` | snow depth, snow totals, snowfall rate |
| `distance` | `mi`, `km` | lightning distance |

If you give one of these without `units=`, it changes the website's own choice: on a website
set to metric, `?speed=kn` gives metric with wind in knots.

Some units never change: %, W/m², AQI, µg/m³, ppm, wind direction in degrees, battery
volts, and so on. The snow gauge's raw `snow_distance` (sensor to snow surface) always stays
in millimetres.

A station's altitude is in feet when the units are `us`, otherwise in metres.

### Reading the `units` object

```json
"units": { "out_temp": "degC", "wind_speed": "km/h", "rain_rate": "mm_per_hour" }
```

These are short codes that never change, so a program can rely on them. For the label to
show a person (`°C`, `mm/h`), look the code up in `GET /data/v2/metrics`.

### Rounding

Values are rounded after converting, to the precision usual for the unit: one decimal for
°F and °C, two for inHg, whole numbers for %. A metric can set its own precision, and the
catalogue (`/data/v2/metrics`) shows it as `decimals`; none does today.

## The endpoints

| Endpoint | What it returns |
|---|---|
| `GET /data/v2/site` | The website itself, and which station is which |
| `GET /data/v2/stations` | The stations this website can see |
| `GET /data/v2/stations/{id}` | One station |
| `GET /data/v2/stations/{id}/reading` | Its latest reading |
| `GET /data/v2/readings` | The latest reading of several stations at once |
| `GET /data/v2/readings/stream` | Each new reading as it arrives |
| `GET /data/v2/stations/{id}/history` | Its readings over a time range, for charts |
| `GET /data/v2/stations/{id}/forecast` | Its forecast |
| `GET /data/v2/stations/{id}/alerts` | Active weather alerts for its location |
| `GET /data/v2/stations/{id}/almanac` | Sunrise, sunset, the moon, and records |
| `GET /data/v2/metrics` | Every metric's label and kind, and every unit's label |

Every endpoint that returns values takes the unit parameters above.

Every parameter and field is listed in the [reference](data-api-v2-reference.md). The same
information as an OpenAPI 3.1 document, which most API tools and code generators can read,
is [`generated/openapi/data.json`](../generated/openapi/data.json).

### Stations

```sh
curl -H "X-API-Key: $KEY" https://backyard.example.com/data/v2/stations
```

```json
{
  "stations": [
    {
      "id": 2,
      "name": "Backyard",
      "device_type": "davis",
      "location": { "latitude": 39.74, "longitude": -104.99, "altitude": 5279 },
      "timezone": "America/Denver",
      "enabled": true,
      "status": "online",
      "last_reading": "2026-12-14T17:05:00Z",
      "metrics": ["out_temp", "out_humidity", "wind_speed", "wind_dir", "dew_point", "feels_like"],
      "website": { "title": "Backyard Weather", "url": "https://backyard.example.com" },
      "units": { "altitude": "ft" }
    }
  ]
}
```

- `device_type` is the type chosen for the station in the admin UI, such as `davis`,
  `campbellscientific` or `snowgauge`.
- `status` is `online` (a reading in the last 10 minutes), `stale` (in the last 24 hours)
  or `offline` (older, or never).
- `metrics` is what the station reports, plus the values the server works out from them.
  Use it to decide what to show: a snow gauge lists `snow_depth`, a weather station
  lists `out_temp`.
- `location` and `timezone` are `null` when they are not set. `website` is left out when
  the station has no website of its own. `units` is left out when there is no location.

`GET /data/v2/stations/2` returns one of these on its own.

### Latest reading

```sh
curl -H "X-API-Key: $KEY" "https://backyard.example.com/data/v2/stations/2/reading?units=metric"
```

```json
{
  "station": 2,
  "time": "2026-12-14T17:05:00Z",
  "units": { "out_temp": "degC", "wind_speed": "km/h", "wind_dir": "deg", "rain_today": "mm" },
  "values": { "out_temp": -2.4, "wind_speed": 11, "wind_dir": 248, "rain_today": null }
}
```

Add `?metrics=out_temp,wind_speed` to get only those.

`values` holds what the station measured and the values the server works out from it, so
your program never has to. You cannot tell them apart, and do not need to. The worked-out
ones are:

| Metric | What it is |
|---|---|
| `wind_gust` | the highest wind speed in the last 10 minutes |
| `rain_today` | rain since midnight, the station's local time |
| `rain_24h`, `rain_48h`, `rain_72h` | rain in the last 24, 48 and 72 hours |
| `rain_storm_total` | rain in the current storm |
| `snow_today`, `snow_24h`, `snow_72h`, `snow_storm_total`, `snow_season_total` | snowfall totals (snow gauges) |
| `snow_depth_corrected` | the snow depth with sensor dips removed (snow gauges) |
| `snowfall_rate` | how fast snow is falling (snow gauges) |
| `dew_point`, `feels_like` | from temperature, humidity and wind |
| `aqi_pm25`, `aqi_pm10` | the US air quality index, from the particle readings |

A station that has not reported for 24 hours has a `time` of `null`.

**A missing key means no value in this reading.** `values` only holds what this reading
has. If a sensor misses one reading, its key is left out of that reading, and comes back
with the next. Treat a missing key the same as `null`.

**Leaving out the units.** Add `units_map=false` and the `units` object is left out. If
your program always asks for the same units, it already knows them, and the answer is
smaller. This is handy on a small device that asks every few seconds.

### Several readings at once

```sh
curl -H "X-API-Key: $KEY" "https://portal.example.com/data/v2/readings?stations=2,5"
```

```json
{ "readings": [ { "station": 2, "time": "...", "units": {...}, "values": {...} },
                { "station": 5, "time": "...", "units": {...}, "values": {...} } ] }
```

Leave out `stations=` for every station the website can see. Each entry is the same as a
single reading. `metrics=` and `units_map=false` work here too.

With `metrics=`, each station gets only the metrics it has. Asking a weather station and a
snow gauge together for `out_temp,snow_depth` gives the weather station `out_temp` and the
snow gauge `snow_depth`.

### Live readings

Instead of asking for the latest reading again and again, you can keep one connection open
and the server sends each reading as soon as it arrives.

```sh
curl -N -H "X-API-Key: $KEY" "https://backyard.example.com/data/v2/readings/stream?stations=2,5&units=metric&units_map=false"
```

It takes the same parameters as `/data/v2/readings`: `stations=`, `metrics=`, the unit
parameters and `units_map=`. What comes back is a stream of lines in the standard
"Server-Sent Events" format, which browsers understand on their own:

```
data: {"station":2,"time":"2026-12-15T17:05:02Z","values":{"out_temp":-2.4,"wind_speed":11}}

data: {"station":5,"time":"2026-12-15T17:05:03Z","values":{"snow_depth":21.5}}

: keepalive

data: {"station":2,"time":"2026-12-15T17:05:05Z","values":{"out_temp":-2.3,"wind_speed":9}}

```

- Each `data:` line is one reading, the same as one entry of `/data/v2/readings`. Each
  station's current reading comes first, then each new one as it arrives.
- A station that has gone quiet sends nothing. Its `time` tells you how old its last
  reading is.
- When nothing has been sent for 15 seconds, the server sends a `: keepalive` line. Ignore
  it; it keeps the connection busy so a dead one is noticed. If your program reads the
  stream itself and hears nothing at all, not even this line, for about 30 seconds, the
  connection is gone. The server notices a client that vanished without closing within
  about a minute and a half.
- The stream ends when someone changes the website's settings on the admin page, or when
  the server restarts. This is normal. Reconnect, waiting a little longer after each failed
  try (1 second, then 2, then 4, up to a minute or so). Ask `/data/v2/readings` every few
  seconds while you wait, so your display stays current. After reconnecting, ask
  `/data/v2/site` again, in case the settings you depend on changed.
- A website allows 256 streams open at once. One more gets `503` with `Retry-After: 30`:
  poll `/data/v2/readings` and try the stream again later.
- A wrong parameter or an unknown station is an ordinary JSON error (`400` or `404`), and
  no stream starts.

In a web page, use the browser's `EventSource`. It reconnects by itself after a dropped
connection, but **not** after an error answer such as the `503` above, or a `502` from a
proxy while the server restarts: then it stops for good (`readyState` is `CLOSED`). So
start a new one yourself, waiting longer each time, and poll meanwhile:

```js
const url = "/data/v2/readings/stream?stations=2&metrics=out_temp,wind_speed&units=metric";
let delay = 1000;

function show(reading) {
  console.log(reading.station, reading.time, reading.values.out_temp);
}

async function poll() {
  const r = await fetch("/data/v2/readings?stations=2&metrics=out_temp,wind_speed&units=metric");
  if (r.ok) (await r.json()).readings.forEach(show);
}

function watch() {
  const live = new EventSource(url);
  live.onopen = () => { delay = 1000; /* ask /data/v2/site again here if you use it */ };
  live.onmessage = (e) => show(JSON.parse(e.data));
  live.onerror = () => {
    if (live.readyState !== EventSource.CLOSED) return; // the browser is retrying
    poll();
    const polling = setInterval(poll, 5000);
    setTimeout(() => { clearInterval(polling); watch(); }, delay);
    delay = Math.min(delay * 2, 60000);
  };
}

watch();
```

The `: keepalive` lines never reach your JavaScript, so the 30-second rule above is only
for programs that read the stream themselves.

### History

```sh
curl -H "X-API-Key: $KEY" "https://backyard.example.com/data/v2/stations/2/history?range=24h&step=1h&metrics=out_temp,rain_incremental"
```

```json
{
  "station": 2,
  "from": "2026-12-13T17:00:00Z",
  "to": "2026-12-14T18:00:00Z",
  "step": "1h",
  "units": { "out_temp": "degF", "rain_incremental": "in" },
  "time": ["2026-12-13T17:00:00Z", "2026-12-13T18:00:00Z", "..."],
  "series": {
    "out_temp": { "mean": [28.1, 27.4, "..."], "min": [27.5, 26.9, "..."], "max": [28.6, 28.0, "..."] },
    "rain_incremental": { "total": [0, 0, "..."] }
  }
}
```

There is one `time` list and, for each metric, one list per kind of summary (`mean`, `min`,
`max`, `total`, and `circular_mean` for wind direction). The lists are the same length, and
an hour with no readings is `null`. Most chart libraries take this as it is.

The parameters, all optional:

| Parameter | Meaning | Default |
|---|---|---|
| `from`, `to` | the time range, like `2026-12-13T00:00Z` | the 24 hours up to now |
| `range` | a length instead of `from`, like `6h`, `7d` | |
| `step` | the time between points, like `15m`, `1h`, `1d` | the stored bucket size (below) |
| `metrics` | which metrics | everything the station reports that has a history |
| `aggregates` | which summaries, like `mean` or `mean,max` | everything the metric keeps |

`from` is included and `to` is not, so two back-to-back requests never give the same point
twice. Both are moved to the step's grid: `from` back, `to` forward. Days are UTC days.

**Which stored data answers.** ModernWeather keeps summaries at four sizes, and the length
of the range picks one:

| Range | Points every | Kept for |
|---|---|---|
| up to 6 hours | 1 minute | 7 days |
| up to 2 days | 5 minutes | 14 days |
| up to 14 days | 1 hour | 90 days |
| longer | 1 day | forever |

If the range starts further back than that size is kept (3 hours from last month, say),
the next coarser size that still has it is used. `step` must be a whole number of the
chosen size: `step=15m` on a 2-day range joins three 5-minute points into one. The newest
point is always up to date, even before the server's summaries have caught up.

Some worked-out metrics have a history too: `dew_point`, `feels_like`, `aqi_pm25`,
`aqi_pm10` and `snow_depth_corrected`, with a `mean` only. The rain and snow totals do not;
ask for `rain_incremental` and add it up, or use the snow gauge's `snow_depth`.

The answer is limited to 10,000 points. Requests the server refuses, with the message you
get:

- `from must be before to.`
- `Use from or range, not both.`
- `That is more than 10,000 points. Use a larger step or a shorter range.`
- `This range is read from hourly readings. Use a step that is a whole number of hourly steps, such as step=1h or step=6h.`
- `1-minute readings are kept for 7 days. Use step=1h for this range.` (the wording names
  the size and the step that would work)
- `wind_dir keeps no such aggregate. Use one of: circular_mean.`
- `rain_24h has no history.`

### Forecast

```sh
curl -H "X-API-Key: $KEY" "https://backyard.example.com/data/v2/stations/2/forecast?units=metric"
curl -H "X-API-Key: $KEY" "https://backyard.example.com/data/v2/stations/2/forecast?span=hourly"
```

`span` is `daily` (the default) or `hourly`. The answer is `station`, `updated` (when the
forecast was fetched), `units`, and a list of `periods`. Each period has `date`, `time`,
`high_temp`, `low_temp`, `temp`, `feels_like_high`, `feels_like_low`, `pop` (chance of
precipitation, %), `precipitation`, `ice`, `snow`, `wind_speed`, `wind_gust`, `wind_dir`,
`weather` (words), `weather_code` and `icon`. Anything the forecast provider did not give
is `null`.

**Use `date` to label days.** `date` is the period's calendar day where the station is,
like `2026-12-15`. `time` is when the period starts, in UTC, and in UTC a day can start
on the day before or after. So for a daily forecast, show the day from `date`, not from
`time`.

**Asking for less.** A small screen often needs only part of the forecast:

```sh
curl -H "X-API-Key: $KEY" "https://backyard.example.com/data/v2/stations/2/forecast?days=7&fields=date,high_temp,low_temp,pop,weather_code"
```

| Parameter | Meaning |
|---|---|
| `days` | only the first N days, 1 to 10 (daily forecast) |
| `hours` | only the first N hours, 1 to 24 (with `span=hourly`) |
| `fields` | only these keys in each period, and only their units in `units` |

If the forecast has fewer periods than you asked for, you get what there is. An unknown
name in `fields` is a `400` that lists the valid ones.

### Alerts

```sh
curl -H "X-API-Key: $KEY" https://backyard.example.com/data/v2/stations/2/alerts
```

`{"station": 2, "alerts": [...]}`, most serious first. Each alert has `id`, `level`
(`warning`, `watch`, `advisory` or `statement`), `name`, `begins_at`, `expires_at`,
`issued_at`, `office`, `sections` (`what`, `where`, `when`, `impacts`, `actions`, when the
alert has them), `summary` and `full_text`. No alerts is an empty list.

### Almanac

```sh
curl -H "X-API-Key: $KEY" "https://backyard.example.com/data/v2/stations/2/almanac?units=metric"
```

```json
{
  "station": 2,
  "units": { "high_temp": "degC", "high_wind_speed": "km/h", "wind_dir": "deg" },
  "sun": { "sunrise": "2026-12-14T14:13:00Z", "sunset": "2026-12-14T23:38:00Z" },
  "moon": { "phase": "Waxing Crescent", "illumination": 0.21, "age_days": 4.3, "crescent_angle": 37.5 },
  "records": {
    "high_temp": { "value": 38.9, "time": "2025-07-11T21:40:00Z" },
    "high_wind_speed": { "value": 98.2, "time": "2026-03-02T05:10:00Z", "wind_dir": 270 }
  }
}
```

`illumination` is the lit fraction, from 0 to 1. `crescent_angle` is how many degrees to turn an upright crescent picture so its lit side
faces the sun, as seen from the station. `sunrise` and `sunset` are `null` where the sun
does not rise or set that day.

### The catalogue

```sh
curl -H "X-API-Key: $KEY" https://backyard.example.com/data/v2/metrics
```

Every unit's display label and the kinds of measurement it is used for, and every metric's
label, kind (`quantity`), the summaries its history keeps
(`aggregates`), and `"derived": true` for the values the server works out. It only changes
when ModernWeather is upgraded.

## Errors

An error has a status and a short message meant for a person:

```json
{ "summary": "No station 7 on this website.", "detail": null }
```

| Status | When |
|---|---|
| `400` | A parameter is wrong: an unknown unit or metric, a bad time, a range that is too long. The message says what to use instead, such as `speed cannot be degC. Use one of: mph, km/h, m/s, kn.` |
| `404` | No such station on this website, or a station id that is not a number |
| `503` | The database cannot be reached, the website is not set up yet, or too many live streams are open (see [Live readings](#live-readings)) |

The management API uses the same error shape.

## Caching

- **Latest readings** (`/reading`, `/readings`) come with an `ETag` and
  `Cache-Control: no-cache`. Poll as often as you like and send the `ETag` back as
  `If-None-Match`: until there is a new reading you get a short `304 Not Modified` instead
  of the whole answer.
- **The site and stations** (`/site`, `/stations`, `/stations/{id}`) can be kept for 15
  seconds.
- **History** reaching up to now is `no-cache`; history entirely in the past, the forecast,
  alerts and almanac can be kept for 60 seconds.
- **The catalogue** can be kept for a day.
- **The live stream** has no `ETag` and is never cached.

Every other JSON answer has an `ETag`, and `If-None-Match` works on all of them. Answers in
different units never share a cache entry.

## gRPC

The service is `modernweather.data.v2.WeatherData`. It answers on the website's own port
(the same address as the JSON) and on the gRPC port (50051 unless you changed it), over
plain HTTP/2 or TLS, whichever the port uses.

**The address you connect to picks the website**, just as the `Host` does for JSON. If you
connect by IP address, set the authority to the website's name (in `grpcurl`,
`-authority backyard.example.com`).

| Call | JSON equivalent |
|---|---|
| `GetSite` | `GET /data/v2/site` |
| `ListStations` | `GET /data/v2/stations` |
| `GetStation` | `GET /data/v2/stations/{id}` |
| `GetReading` | `GET /data/v2/stations/{id}/reading` |
| `GetReadings` | `GET /data/v2/readings` |
| `GetHistory` | `GET /data/v2/stations/{id}/history` |
| `GetForecast` | `GET /data/v2/stations/{id}/forecast` |
| `GetAlerts` | `GET /data/v2/stations/{id}/alerts` |
| `GetAlmanac` | `GET /data/v2/stations/{id}/almanac` |
| `GetCatalog` | `GET /data/v2/metrics` |
| `WatchReadings` | `GET /data/v2/readings/stream`: the current reading of each station, then each new one as it arrives |

Differences from JSON:

- **Units** are a `UnitChoice` message. An unset preset means the website's choice; an
  unset quantity follows the preset. A unit that does not fit (`speed = UNIT_DEG_C`) is
  `INVALID_ARGUMENT`.
- **Values** are a `Values` message with one optional field per metric, named as in JSON
  (`out_temp`, `snow_depth`). An unset field is JSON's `null`.
- **Forecast** periods have `date` as a `YYYY-MM-DD` string, unset when JSON's is `null`.
  `days`, `hours` and `fields` are JSON only; `GetForecast` always sends the whole forecast.
- **History** lists cannot hold an empty slot, so an empty point holds `0` and its position
  is listed in that metric's `missing` list.
- **Errors** are gRPC status codes with the same message: `INVALID_ARGUMENT` for 400,
  `NOT_FOUND` for 404, `UNAVAILABLE` for 503.
- `WatchReadings` ends with `UNAVAILABLE` when the server stops or is reconfigured;
  reconnect and you get the current readings again.

### Getting the `.proto` files

Two files describe the service:

- `data_v2.proto`, the service and its messages;
- `data_v2_values.proto`, the `Values` message and the `Unit` list, which it imports.

Each release archive (`.tar.gz`) has both in its `proto/` folder. In the source they are
`crates/mw-proto/proto/data_v2.proto` and `generated/proto/data_v2_values.proto`. Use the
files from the release you are running: new metrics add new fields, and old fields are
never renumbered or reused.

An example with `grpcurl`, run from the folder holding the two files:

```sh
grpcurl -plaintext -authority backyard.example.com \
  -import-path . -proto data_v2.proto \
  -d '{"station": 2, "units": {"preset": "UNIT_PRESET_METRIC"}}' \
  192.168.1.20:50051 modernweather.data.v2.WeatherData/GetReading
```
