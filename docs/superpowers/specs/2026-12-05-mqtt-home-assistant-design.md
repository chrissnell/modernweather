# MQTT output for Home Assistant — design

Date: 2026-12-05
Status: approved in brainstorming, awaiting spec review

## Goal

A Modernweather station shows up in Home Assistant as a device with all of its sensors, with no
YAML on the Home Assistant side. The user enters a broker address, username and password in
Modernweather and nothing else.

## Scope

- **Send only.** Modernweather publishes; it never takes readings or commands from MQTT. The one
  subscription it holds is `homeassistant/status`, used only to re-send discovery (below).
- **Every measurement the station actually reports**, enabled, plus daily totals and, for snow
  gauges, the snow totals.
- **One update interval** for everything, default 30 s, adjustable per output.
- Out of scope: receiving data over MQTT (`Transport::MqttSub` stays a future collector), commands
  from Home Assistant, monthly/yearly almanac records.

## How it fits the architecture

It is the stream sink sketched in `docs/service-architecture.md` §9.2:

| File | Change |
|---|---|
| `crates/mw-pipeline/src/sink/mqtt.rs` | new: `impl Sink`, the per-station state and the tick |
| `crates/mw-pipeline/src/sink/mqtt/discovery.rs` | new: builds the discovery message from the metric registry |
| `crates/mw-pipeline/src/sink/mod.rs` | register the sink |
| `crates/mw-pipeline/src/plan.rs` | one arm: `Trigger::OnReading { All, Lossy, 5s }`, never wrapped in `SpooledSink` |
| `crates/mw-store/src/config/types.rs` | `MqttOutputConfig` |
| `crates/mw-api-mgmt` | test-connection and find-Home-Assistant endpoints |
| `ui/` | the MQTT output card |

Delivery is **Lossy**. Late readings are worse than missing ones here: Home Assistant would record
them at the time they arrive, not the time they were measured. A slow or absent broker therefore
never slows the database writer or any other output.

Client library: `rumqttc`, MQTT 3.1.1, plain TCP on 1883 or TLS on 8883.

## Configuration

`MqttOutputConfig`, edited from one card on the management UI's outputs page:

| Field | Default | Notes |
|---|---|---|
| `host` | pre-filled by Find Home Assistant, else empty | |
| `port` | 1883 | 8883 when `tls` is on |
| `tls` | off | system roots; no client certificates in this version |
| `username`, `password` | — | password stored as a secret like the uploaders' |
| `interval` | 30 s | minimum 5 s |
| `stale_after` | 5 min | silence before a station is marked offline |
| `stations` | all | list form, per `docs/collector.md` (fleet-level kinds take a list) |
| `topic_prefix` | `modernweather` | |
| `discovery_prefix` | `homeassistant` | |

### Test connection

A button on the card. The management API connects with the entered values, without saving them,
and returns one of: connected; wrong username or password; broker refused (not authorised);
can't reach host; TLS failure. The UI shows that sentence as is.

### Find Home Assistant

When the card is opened with no host set, the UI calls the management API, which browses mDNS for
`_home-assistant._tcp.local.` for up to 3 seconds (crate `mdns-sd`). If it finds an instance, the
host field is pre-filled with its address and the card says "Found Home Assistant at …". The
Mosquitto add-on runs on the same host, so port 1883 is right. The user can edit the field, and
still types the username and password. If nothing answers (common under Docker or Kubernetes
without host networking), the field stays empty with the hint `homeassistant.local`.

## Topics

`<id>` is the station's ID, not its name, so renaming a station breaks nothing. All topics are
published **retained**, QoS 1.

| Topic | Payload | Sent |
|---|---|---|
| `modernweather/<id>/state` | one JSON object: live readings, daily totals, snow totals | every `interval` |
| `modernweather/<id>/availability` | `online` / `offline` | on change |
| `modernweather/status` | `online` / `offline` | `online` on connect; `offline` is the MQTT last will, and is also sent on clean shutdown |
| `homeassistant/device/modernweather_<id>/config` | device discovery message | on connect, on Home Assistant restart, when the sensor set changes |

### The state message

```json
{
  "out_temp": 41.2,
  "out_humidity": 87,
  "wind_speed": 6.0,
  "wind_gust": 18.0,
  "wind_dir": 225,
  "day_rain": 0.12,
  "temp_high_today": 44.8,
  "temp_low_today": 33.1,
  "wind_gust_today": 27.0,
  "snow_depth": 120.0,
  "snow_today": 1.4,
  "snow_last24": 2.1,
  "snow_last72": 4.7,
  "snow_storm": 4.7,
  "snow_season": 31.0,
  "snowfall_rate": 0.3
}
```

Keys are the registry `key` for measurements, and fixed names for the derived fields. Every field
the discovery message advertises is present on every tick. A value missing from the latest reading
is `null`, which Home Assistant shows as *unknown*.

## Which sensors a station gets

- **Measurements:** every registry metric this station has reported a non-null value for since
  Modernweather started (seeded at startup from the station's most recent stored reading). A new
  measurement appearing later (say, a rain gauge is added) re-sends discovery. A station that has
  never reported has no device until its first reading.
- **Wind gust:** `wind_gust` is the highest `wind_speed` seen since the previous tick, so a 30 s
  interval never misses a gust.
- **Daily totals:** `day_rain` (the same daily rain figure the website shows), and
  `temp_high_today`, `temp_low_today` and `wind_gust_today`. The last three are kept by the sink as
  running max/min, reset at the station's local midnight (the station's time zone, per
  service-architecture Decision 24), and seeded at startup from today's stored readings. Each is
  only included if the underlying measurement is.
- **Snow gauge stations:**
  - `snow_depth`, live, mm.
  - `snow_distance`, the raw sensor distance in mm, **disabled by default** in Home Assistant.
  - The seven totals from `snow_totals_cache`, in inches, read on each tick: `snow_depth_total`
    (the cache's `snowdepth`), `snow_today`, `snow_last24`, `snow_last72`, `snow_storm`,
    `snow_season`, `snowfall_rate`. These are the numbers `/snow` and the iOS app show.
- `snow_distance` is the only sensor disabled by default. Everything else is enabled.

## The discovery message

One message per station, using Home Assistant device-based discovery:

- `device`: identifiers `["modernweather_<id>"]`, name = station name, manufacturer
  `Modernweather`, model = station type, `sw_version`, `configuration_url` = the station's web page.
- `origin`: name `Modernweather`, version, support URL.
- `state_topic`: `modernweather/<id>/state`.
- `availability`: both `modernweather/status` and `modernweather/<id>/availability`, with
  `availability_mode: all`.
- One component per sensor: `platform: sensor`, `unique_id: modernweather_<id>_<field>`, `name`
  from the registry `label`, `unit_of_measurement` from the registry `unit` mapped to Home
  Assistant's unit strings, `device_class` and `state_class` from a mapping table, and
  `value_template: "{{ value_json.<field> }}"`.

`unique_id` is built from the registry key, which the registry snapshot guarantees never changes,
so Home Assistant history survives upgrades. With `device_class` set, Home Assistant converts units
to the user's preference. This is why snow depth in mm and snow totals in inches show the same way.

The registry-to-Home-Assistant mapping (unit string, `device_class`, `state_class`) is a table in
`discovery.rs`, keyed by registry unit and key. A metric with no entry is still published, with
unit and no device class. A unit test fails if a registry unit has no mapping, so a new unit can't
be forgotten silently.

Daily totals and snow totals use `state_class: total` (rain, snow) or `measurement` (high, low,
gust). Live readings use `measurement`.

## Availability

- **Modernweather down:** the broker publishes the last will `offline` to `modernweather/status`
  when the connection drops. Every sensor of every station goes unavailable.
- **Station silent:** no reading for `stale_after` publishes `offline` to that station's
  availability topic. The next reading publishes `online`. This covers a dead snow gauge: unlike
  `/snow`, which by contract (Q-16) shows the last depth forever, Home Assistant shows
  *unavailable*. `/snow` is unchanged.

## Home Assistant restarts

The sink subscribes to `homeassistant/status`. On `online` it re-publishes every discovery message
and the latest state. Retained discovery alone usually suffices; this covers brokers without
persistence.

## Removal

When the output is disabled or a station is removed from `stations`, the sink publishes an empty
retained payload to that station's discovery topic (Home Assistant deletes the device), and clears
its retained `state` and `availability` topics.

## Errors

The card shows a traffic-light status:

| Status | When | Example text |
|---|---|---|
| green | connected, publishing | "Connected, last sent 12 s ago" |
| amber | connection lost, retrying, under 10 minutes | "Can't reach homeassistant.local, retrying" |
| red | broker rejected the credentials, or amber for 10 minutes | "Broker rejected the username or password" |

- Reconnect backoff: 1 s, doubling, capped at 60 s. A credentials rejection retries every 5
  minutes, so fixing the account in Home Assistant fixes it with no change in Modernweather.
- On reconnect: discovery, `online`, then the latest state immediately.
- Readings during an outage are dropped and counted.
- Self-metrics through `mw-obs`: `mqtt_published_total`, `mqtt_dropped_total`,
  `mqtt_reconnects_total`, `mqtt_connected` (gauge), labelled by output.
- Log lines are plain sentences naming the broker and the reason.

## Testing

**Unit tests (no broker):**
- discovery message for a Davis-style station and for a snow gauge, compared to golden JSON
  fixtures
- every registry unit has a Home Assistant mapping
- `wind_gust` is the max since the last tick, and resets after it
- daily high/low/gust reset at the station's local midnight, including a DST change day
- the state message contains exactly the advertised fields, with `null` for missing values
- a station goes `offline` after `stale_after` and back `online` on the next reading
- a newly reported measurement triggers re-discovery

**Integration tests** against `eclipse-mosquitto` in Docker, password auth on:
- state arrives retained, on the interval
- killing the client connection makes the broker publish `offline` on `modernweather/status`
- publishing `homeassistant/status: online` re-sends discovery
- wrong password yields the "rejected" status
- disabling the output clears the retained discovery topic
- test connection returns each failure sentence

**Manual check:** Home Assistant and Mosquitto in Docker, with Modernweather pointed at them. The
device and sensors appear, units convert, and stopping Modernweather turns them unavailable.
Commands go in the implementation plan, for the owner to run.

## Documentation

`docs/connect-home-assistant.md`, in the style of the install guides, for hobbyists: install the
Mosquitto add-on, create a Home Assistant user for Modernweather, open the MQTT card (address
pre-filled), enter the user, press Test, save. Plus a short troubleshooting section keyed to the
card's red and amber messages.

## Decisions

1. Send only; the only subscription is `homeassistant/status`. *Amended by the
   implementation:* the publisher also subscribes to `<discovery prefix>/device/+/config`, to
   find and remove its own stale devices (`<node>_<station id>`). It never acts on anything
   else it receives.
2. Built into Modernweather as the §9.2 stream sink, not a bridge program or a Home Assistant
   integration.
3. Every measurement the station reports is a sensor, enabled; only `snow_distance` starts
   disabled.
4. One interval for everything, default 30 s, adjustable; one retained state message per station.
5. Lossy delivery; nothing is replayed after an outage.
6. Wind gust is the max since the last tick.
7. Daily high, low and peak gust are computed in the sink, reset at station-local midnight.
8. Snow totals come from `snow_totals_cache`, so Home Assistant matches `/snow`.
9. A silent station shows unavailable in Home Assistant after `stale_after`, unlike `/snow`.
10. Topics use the station ID, and sensor IDs use registry keys, so renames and upgrades keep
    history.
11. Device-based discovery, one message per station.
12. The setup card finds Home Assistant over mDNS and pre-fills the host.

## Open questions

1. Whether `day_rain` is always available from the pipeline for every station kind, or must be
   taken from the rainfall rollover (service-architecture Decision 24) for stations that only report
   incremental rain. The implementation plan should settle this by reading the rollover code.
2. Display precision per sensor (`suggested_display_precision`). Default to the registry's
   formatting if it has one, otherwise one decimal place.
