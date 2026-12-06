# MQTT output for Home Assistant — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A ModernWeather station shows up in Home Assistant as a device with all of its sensors. The owner enters a broker address, username and password on one management page, and nothing else.

**Architecture:** A new `mw_output::mqtt` module holds everything that talks MQTT. It has a pure core (the Home Assistant mapping, per-station accumulators, the state and discovery messages, the traffic-light status) and three components. `mqtt:fold` is a `Trigger::OnReading { All, Lossy, 5s }` body that folds readings into shared per-station state and does no I/O. `mqtt:publish` is a `Trigger::Service` that owns the broker connection and sends on the interval. `mqtt:retire` is a `Trigger::OnStartup` that removes the devices from Home Assistant when the output is switched off. Configuration is one SQLite row plus a station list, edited through a new management resource (`/api/v1/mqtt`) and a new page at `/share/home-assistant`. The management API reaches the broker (Test) and the network (Find Home Assistant) through a probe trait that the binary implements.

**Tech Stack:** Rust 1.96, `rumqttc` 0.25 (MQTT 3.1.1, `rustls` with `ring`), `mdns-sd` 0.22, `serde_json`, sqlx/SQLite, axum + utoipa (management API), SvelteKit 2 / Svelte 5 + vitest (UI), Mosquitto in Docker for the broker tests.

**Spec:** `docs/superpowers/specs/2026-12-05-mqtt-home-assistant-design.md`.

**Where this plan departs from the spec.** List these in the PR description.

1. **The code lives in `mw-output`, not `mw-pipeline`.** The spec's file table (taken from `docs/service-architecture.md` §9.2) names `crates/mw-pipeline/src/sink/mqtt.rs`, `crates/mw-pipeline/src/plan.rs` and `crates/mw-store/src/config/types.rs`. None of the three exists. More importantly, `ci/layers.toml` rule `webpki-roots-only-for-the-uploaders` lets only `mw-output` name a TLS trust store. `mw-output` already holds the process's one outbound TLS client configuration (`https::tls_config`), and its `forbidden` list (`sqlx`, `mw-store`) is the right one for a sink. Recorded as amendment **A-MQTT-1**.
2. **Three components, not one `OnReading` arm.** An `OnReading` body runs only when a reading arrives, so it cannot send on a timer, notice a silent station or keep a broker connection alive. Lossy batches also hold exactly one envelope (`mw_pipeline::stream::LossySubscription::next_batch`). The split is: `mqtt:fold` (the spec's `OnReading { All, Lossy, 5s }`, never wrapped in `SpooledSink`), `mqtt:publish` (`Service`), and `mqtt:retire` (`OnStartup`, planned only while the output is off). `Shared`, which the binary keeps in `boot::Slots` across re-plans, is the hand-off between them. `mw_pipeline::rollup` uses the same pattern.
3. **TLS trusts the compiled-in public roots (`webpki-roots`), not the system's.** This matches `mw_output::https` and the reasoning in `ci/layers.toml`: the binary is static musl, and a container's `/etc/ssl/certs` belongs to its base image. A broker with a self-signed or private-CA certificate is not supported in this version. Home Assistant's Mosquitto add-on uses port 1883 without TLS by default.
4. **The traffic light comes from `GET /api/v1/mqtt/status`, not from the component badge.** The supervisor's badge has no "amber for 10 minutes, then red" rule, and a credentials failure would show as "Retrying". The publisher reconnects inside its own loop (1 s doubling to 60 s, or 5 minutes after a credentials refusal) and stays `Running`. It writes its own status into `Shared`.
5. **A wrong password and "not authorised" are both red, with the same status sentence.** For MQTT 3.1.1, Mosquitto, which Home Assistant's add-on is, refuses a wrong password with code 5 ("not authorised"), not code 4 ("bad username or password"). The Test button keeps the two sentences apart.
6. **Spec open question 1 (daily rain), settled by reading the code.** `/latest` computes `dayrain` as the day-window sum of `rain_incremental` (`mw_api_legacy::render`), which only Ambient and Campbell report. Davis and WLL report `day_rain` themselves and no `rain_incremental`. Snowgauge and AirGradient report neither. So `day_rain` uses the window value when there is one, otherwise the station's own `day_rain`. It is advertised when the station has reported either metric. *Seen while reading, not fixed here:* `/latest` appears to report `dayrain` 0 for Davis and WLL stations. That needs its own issue.
7. **Spec open question 2 (display precision).** The registry has no precision field, so `ha::precision` decides by unit: 0 decimals for %, °, AQI, ppm, mm, counts and codes; 2 for in, inHg, in/h and V; otherwise 1.
8. **`state_class`.** Daily and running totals (`day_rain`, `storm_rain`, `month_rain`, `year_rain`, the ET totals, and the snowfall totals) use `total`. Snow depth (live and from the totals cache) and `snowfall_rate` use `measurement`. Home Assistant refuses `total` on a `precipitation_intensity` sensor, and depth is not something that accumulates.
9. **Names.** The manufacturer and origin are spelled `ModernWeather`, as in every other user-facing string. Self-metrics carry the `mw_` prefix required by §5.10: `mw_mqtt_published_total`, `mw_mqtt_dropped_total`, `mw_mqtt_reconnects_total`, `mw_mqtt_connected`.
10. **Station ID is the integer `config.stations.id`**, as the spec says. `StationProjection` does not carry it, so `MqttConfig::mqtt_stations` does.
11. **The device's `configuration_url`** is `https://<hostname>/` of the first website whose primary or snow station is this station. When no website shows the station, it is left out.
12. **Removal needs the row to exist.** "Off" is the page's switch, which keeps the row; `mqtt:retire` then clears the devices. The page offers no delete. If `DELETE /api/v1/mqtt` is called, nothing is cleared from the broker. Each device's object id is `<node>_<station id>`, where `<node>` is the topic prefix with every character outside `[A-Za-z0-9_-]` replaced by `_`; the discovery topic, `identifiers` and `unique_id` all use it, so the default prefix keeps `modernweather_<id>`. When the publisher starts, it also removes any retained `<node>_<integer>` device for its own `<node>` whose station is no longer in its list; `mqtt:retire` removes only its own `<node>_<integer>` devices. Two ModernWeather servers sharing one broker therefore need different topic prefixes and the same discovery prefix (Home Assistant listens on only one), and the guide says so. Changing the topic prefix later leaves the old devices behind; the guide says to remove them in Home Assistant or to switch the output off and save first.
13. **The broker tests run from `ci/mqtt/run-tests.sh`** and in a new on-demand job in `full.yml`, not in the required PR gate, the same as the TimescaleDB tests.

---

## Before you start

**Branch and worktree.** Several agents share the main checkout; never `git switch` there. Branch from the design branch so the spec and this plan come along:

```bash
cd /Users/cjs/dev/modernweather
git fetch origin
git worktree add .claude/worktrees/mqtt-output -b output/mqtt-home-assistant design/mqtt-home-assistant
cd .claude/worktrees/mqtt-output
```

All paths below are relative to that worktree.

**Facts about this codebase you need:**

- `ci/layers.toml` is enforced by `cargo xtask gate layout`. Rules that bite here:
  - No print macros, `dbg!`, `io::stdout` or `io::stderr` in any crate source, **including comments and tests** (`no-stdout-logging`). Log with `tracing`.
  - No crate other than `mw-types` and `mw-proto` may contain the string `generated/`, even in a comment.
  - `anyhow` is allowed only in the `modernweather` crate. Library crates use `thiserror`.
  - No `unwrap_or(0.` style zero-fills outside `mw-api-legacy`.
  - `mw-output` may not depend on `sqlx` or `mw-store`. `mw-api-mgmt` may not depend on `sqlx`, `mw-store` or `mw-pipeline`. Crates in the same layer may not depend on each other, so `mw-api-mgmt` cannot name `mw-output`. The binary connects them.
- `clippy.toml` bans `tokio::task::spawn`, `std::thread::spawn` and `tokio::time::interval`, in tests too (`--all-targets`). Use `tokio::time::sleep` / `sleep_until` inside a component's own loop, and `tokio::join!` / `tokio::select!` in tests.
- Every dependency in a `crates/*/Cargo.toml` is `workspace = true`. Adding a third-party crate means a `[workspace.dependencies]` entry with a comment saying why, plus an amendment in `docs/reconciliation.md` (DESIGN.md D-32).
- Self-metrics are `metrics::counter!` / `gauge!` calls with the `mw_` prefix and closed label sets. Each crate has a `metrics::register()` that describes them; the binary calls it.
- SQLite config migrations are `migrations/config/YYYYMMDDHHMMSS_name.sql`, embedded by `mw_store::config_db::MIGRATOR`. The tests in `config_db.rs` forbid `IF NOT EXISTS`, `IF EXISTS` and `OR REPLACE`, and require that running a migration body a second time fails.
- Saving configuration re-plans in-process (`crates/modernweather/src/admin.rs`). A component restarts only when its `ComponentSpec` fingerprint changes, so every saved setting must feed its `config_digest`.
- Generated management API types: after changing `mw-api-mgmt` handlers, run `cargo xtask mgmt-schema` and commit `generated/openapi/management.json` and `generated/ts/mgmt-api.d.ts`. The `mgmt-schema-drift` gate checks them.
- UI: `pnpm` in `ui/`. Unit tests are `ui/tests/unit/*.test.ts` against plain TS modules (vitest, node environment). There are no component tests. Every user-facing string lives in `ui/src/lib/copy/`, and hints are at most 90 characters (`cargo xtask gate ui-copy`).
- Local clippy: Homebrew's clippy shadows rustup's. For parity with CI use `PATH=~/.rustup/toolchains/1.96.0-aarch64-apple-darwin/bin:$PATH cargo clippy …`.

## File map

**Create**

| File | Responsibility |
|---|---|
| `crates/mw-output/src/mqtt.rs` | Module root: `Shared`, re-exports |
| `crates/mw-output/src/mqtt/ha.rs` | Registry unit/key → Home Assistant unit, device class, state class, precision |
| `crates/mw-output/src/mqtt/fields.rs` | `Field`: what a station advertises, measured and derived |
| `crates/mw-output/src/mqtt/board.rs` | `StationBoard`: per-station accumulator (latest reading, gust, daily high/low/gust, staleness) |
| `crates/mw-output/src/mqtt/state.rs` | The state message |
| `crates/mw-output/src/mqtt/discovery.rs` | The discovery message |
| `crates/mw-output/src/mqtt/settings.rs` | `MqttSettings`, `RawSettings`, `Topics`, defaults |
| `crates/mw-output/src/mqtt/status.rs` | Traffic-light status |
| `crates/mw-output/src/mqtt/client.rs` | `rumqttc` options, error → `Trouble`, retry delay, clearing a station |
| `crates/mw-output/src/mqtt/fold.rs` | `mqtt:fold` body |
| `crates/mw-output/src/mqtt/publisher.rs` | `mqtt:publish` body |
| `crates/mw-output/src/mqtt/retire.rs` | `mqtt:retire` body |
| `crates/mw-output/src/mqtt/probe.rs` | Test connection, find Home Assistant |
| `crates/mw-output/src/mqtt/plan.rs` | `MqttConfig`, `register` |
| `crates/mw-output/src/mqtt/fixtures/discovery-davis.json` | Golden discovery message |
| `crates/mw-output/src/mqtt/fixtures/discovery-snowgauge.json` | Golden discovery message |
| `crates/mw-output/tests/mqtt_broker.rs` | Tests against a real Mosquitto |
| `ci/mqtt/run-tests.sh`, `ci/mqtt/mosquitto.conf` | Start Mosquitto and run those tests |
| `migrations/config/20261206120000_mqtt_output.sql` | `mqtt_output`, `mqtt_station` tables |
| `crates/mw-api-mgmt/src/mqtt.rs` | `MqttInput`, `MqttView`, probe trait and result types, field checks |
| `crates/modernweather/src/mqtt_probe.rs` | `MqttProbe` impl |
| `ui/src/lib/mqtt.ts` | Form logic for the page (testable) |
| `ui/tests/unit/mqtt.test.ts` | Its tests |
| `ui/src/routes/share/home-assistant/+page.svelte` | The page |
| `docs/connect-home-assistant.md` | Owner's guide |

**Modify**

| File | Change |
|---|---|
| `Cargo.toml` | `rumqttc`, `mdns-sd` workspace entries |
| `crates/mw-output/Cargo.toml` | depend on them |
| `crates/mw-output/src/lib.rs` | `pub mod mqtt;` |
| `crates/mw-output/src/https.rs` | `tls_config` becomes `pub(crate)` |
| `crates/mw-output/src/metrics.rs` | four MQTT series |
| `crates/mw-store/src/config_db.rs` | `MqttOutputRow`, `mqtt_output()` |
| `crates/mw-store/src/config_admin.rs` | `MqttWrite`, `Change::{PutMqtt, DeleteMqtt}`, apply, snapshot, restore |
| `crates/mw-store/src/lib.rs` | re-export `MqttWrite` |
| `crates/modernweather/src/config.rs` | `Config` fields, load, `set_mqtt`, `impl MqttConfig` |
| `crates/modernweather/src/boot.rs` | `Slots` holds `Shared`; registrar; probe wiring |
| `crates/modernweather/src/view.rs` | view and change translation |
| `crates/modernweather/src/main.rs` (or wherever `mod gauge;` is declared) | `mod mqtt_probe;` |
| `crates/mw-api-mgmt/src/{lib.rs,change.rs,view.rs,routes.rs,display.rs}` | resource, routes, display name |
| `generated/openapi/management.json`, `generated/ts/mgmt-api.d.ts` | regenerated |
| `ui/src/lib/copy/share.ts`, `ui/src/lib/live/config.svelte.ts`, `ui/src/lib/pages.ts`, `ui/src/routes/share/+page.svelte` | page registration |
| `ci/layers.toml` | `mw-output` responsibility text |
| `docs/reconciliation.md` | amendments A-MQTT-1, A-MQTT-2 |
| `docs/service-architecture.md` | §5.10 rows; §9.2 points at the real files |
| `.github/workflows/full.yml` | broker test job |
| `INSTALL.md` | link to the new guide |

---

### Task 1: Dependencies and amendments

**Files:**
- Modify: `Cargo.toml` (`[workspace.dependencies]`)
- Modify: `crates/mw-output/Cargo.toml`
- Modify: `ci/layers.toml` (the `mw-output` `[[crate]]` block)
- Modify: `docs/reconciliation.md` (append)

- [ ] **Step 1: Add the workspace entries**

In `Cargo.toml`, after the `webpki-roots = "1"` line, add:

```toml
# MQTT to Home Assistant (docs/reconciliation.md A-MQTT-1). `default-features = false` is
# load-bearing: the default `use-rustls` turns on `tokio-rustls/default`, which is `aws-lc-rs`,
# and A-W8-3 chose `ring`. `use-rustls-no-provider` keeps the TLS transport and takes the
# one `rustls::ClientConfig` this process builds (`mw_output::https::tls_config`). It still
# compiles `rustls-native-certs` in; that code is never called, because the configuration
# is always injected.
rumqttc = { version = "0.25", default-features = false, features = ["use-rustls-no-provider"] }
# Finding Home Assistant on the local network, for the MQTT page (A-MQTT-2). Its own thread
# and socket live inside the crate; nothing here spawns. `default-features = false` drops
# `logging`, which would pull `log` in as a direct dependency of this crate's users.
mdns-sd = { version = "0.22", default-features = false, features = ["async"] }
```

- [ ] **Step 2: Depend on them from `mw-output`**

In `crates/mw-output/Cargo.toml`, under `[dependencies]`, after `serde_json.workspace = true`:

```toml
# The MQTT output (A-MQTT-1): the broker client, and the mDNS lookup the management page's
# "Find Home Assistant" uses. Both are here for the reason the HTTPS uploaders are: this is
# the one crate that may hold a TLS trust store.
rumqttc.workspace = true
mdns-sd.workspace = true
```

- [ ] **Step 3: Check the TLS stack stayed `ring`-only**

Run: `cargo tree -p mw-output -i aws-lc-rs`
Expected: `error: package ID specification `aws-lc-rs` did not match any packages` (it is not in the graph).

Run: `cargo tree -p mw-output -i rustls@0.23 | head -5`
Expected: one `rustls v0.23.x` with `mw-output` and `rumqttc` among its dependents. A second `rustls` version means `rumqttc`'s `tokio-rustls` did not unify; stop and check versions.

- [ ] **Step 4: Widen `mw-output`'s responsibility**

In `ci/layers.toml`, in the `name = "mw-output"` block, replace the `responsibility = …` line with:

```toml
responsibility = "Third-party integrations: rate-limited outputs, the Aeris fetchers, and the MQTT output to Home Assistant"
```

and add this line to the comment block above it:

```toml
# Widened again by A-MQTT-1: the MQTT output needs the same outbound TLS trust store.
```

- [ ] **Step 5: Write the amendments**

Append to `docs/reconciliation.md`:

```markdown
### A-MQTT-1 — The MQTT output lives in `mw-output`, and D-32 gains `rumqttc`

*Proposed by docs/superpowers/plans/2026-12-05-mqtt-home-assistant.md, 2026-12-05.*

*What was found.* docs/service-architecture.md §9.2 places an MQTT publisher in
`mw-pipeline` as one `OnReading` arm. Three things stop that. `ci/layers.toml` lets only
`mw-output` name `webpki-roots`, and a broker on 8883 needs a trust store. An `OnReading`
body runs only when a reading arrives, so it cannot send on a timer, notice a silent station
or keep a connection alive. And D-32's crate table has no MQTT client.

*What was chosen.* `mw_output::mqtt`, as three components: `mqtt:fold`
(`OnReading { All, Lossy, 5s }`, no I/O), `mqtt:publish` (`Service`, owns the connection)
and `mqtt:retire` (`OnStartup`, while the output is off). The client is `rumqttc` 0.25 with
`default-features = false, features = ["use-rustls-no-provider"]`, handed
`mw_output::https::tls_config()`, so there is still one TLS client configuration and one
trust store in the process.

*What that leaves.* `rumqttc` compiles `rustls-native-certs` in, and nothing calls it. A
broker whose certificate does not chain to a public root cannot be used over TLS in this
version.

### A-MQTT-2 — D-32 gains `mdns-sd`

*Proposed by the same plan, 2026-12-05.*

*What was found.* The MQTT page pre-fills the broker address by browsing for
`_home-assistant._tcp.local.`, and D-32 names no mDNS crate.

*What was chosen.* `mdns-sd` 0.22, `default-features = false, features = ["async"]`, used
only by `mw_output::mqtt::probe::find_home_assistant`. It runs its own thread and socket for
the three seconds of a lookup and is shut down afterwards.
```

- [ ] **Step 6: Build and run the layout gate**

Run: `cargo build -p mw-output && cargo xtask gate layout`
Expected: both succeed.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock crates/mw-output/Cargo.toml ci/layers.toml docs/reconciliation.md
git commit -m "build: add rumqttc and mdns-sd for the MQTT output"
```

---

### Task 2: The Home Assistant mapping (`ha.rs`)

**Files:**
- Create: `crates/mw-output/src/mqtt.rs`
- Create: `crates/mw-output/src/mqtt/ha.rs`
- Modify: `crates/mw-output/src/lib.rs`

- [ ] **Step 1: Create the module root**

`crates/mw-output/src/mqtt.rs`:

```rust
//! The MQTT output to Home Assistant.
//!
//! docs/superpowers/specs/2026-12-05-mqtt-home-assistant-design.md is the design, and
//! docs/reconciliation.md A-MQTT-1 explains why it lives here and is three components:
//! `mqtt:fold` folds readings into [`Shared`], `mqtt:publish` sends from it on the interval,
//! and `mqtt:retire` removes the devices from Home Assistant while the output is off.

pub mod ha;
```

In `crates/mw-output/src/lib.rs`, add `pub mod mqtt;` to the module list (alphabetical, after `pub mod metrics;`).

- [ ] **Step 2: Write the failing tests**

`crates/mw-output/src/mqtt/ha.rs`:

```rust
//! The registry's units and keys in Home Assistant's terms.

#[cfg(test)]
mod tests {
    use super::*;
    use mw_types::{METRICS, UNITS};

    #[test]
    fn every_registry_unit_is_mapped() {
        let missing: Vec<&str> = UNITS
            .iter()
            .map(|u| u.name)
            .filter(|name| unit(name).is_none())
            .collect();
        assert!(missing.is_empty(), "registry units with no Home Assistant mapping: {missing:?}");
    }

    #[test]
    fn every_metric_unit_is_a_registry_unit() {
        for m in METRICS.iter() {
            assert!(unit(m.unit).is_some(), "{} has unit {} with no mapping", m.name, m.unit);
        }
    }

    #[test]
    fn text_and_times_are_not_numbers() {
        assert_eq!(unit("text"), Some(Unit::NotNumeric));
        assert_eq!(unit("timestamp"), Some(Unit::NotNumeric));
        assert_eq!(unit("ms_epoch"), Some(Unit::NotNumeric));
    }

    #[test]
    fn device_classes_follow_unit_and_key() {
        assert_eq!(device_class("degF", "out_temp"), Some("temperature"));
        assert_eq!(device_class("percent", "out_humidity"), Some("humidity"));
        assert_eq!(device_class("percent", "soil_hum3"), Some("moisture"));
        assert_eq!(device_class("inHg", "barometer"), Some("atmospheric_pressure"));
        assert_eq!(device_class("in", "day_rain"), Some("precipitation"));
        assert_eq!(device_class("in", "day_et"), None);
        assert_eq!(device_class("in_per_hour", "rain_rate"), Some("precipitation_intensity"));
        assert_eq!(device_class("mm", "snow_depth"), Some("distance"));
        assert_eq!(device_class("ppm", "co2"), Some("carbon_dioxide"));
        assert_eq!(device_class("ug_per_m3", "pm25_in"), Some("pm25"));
        assert_eq!(device_class("ug_per_m3", "pm10_in_aqin"), Some("pm10"));
        assert_eq!(device_class("deg", "wind_dir"), None);
    }

    #[test]
    fn totals_and_codes() {
        assert_eq!(state_class("in", "day_rain"), Some("total"));
        assert_eq!(state_class("in", "year_et"), Some("total"));
        assert_eq!(state_class("degF", "out_temp"), Some("measurement"));
        assert_eq!(state_class("state", "batt_out"), None);
        assert_eq!(state_class("code", "forecast_icon"), None);
    }

    #[test]
    fn precision_by_unit() {
        assert_eq!(precision("percent"), 0);
        assert_eq!(precision("inHg"), 2);
        assert_eq!(precision("degF"), 1);
    }
}
```

- [ ] **Step 3: Run the tests to see them fail**

Run: `cargo test -p mw-output mqtt::ha`
Expected: compile errors, because `unit`, `Unit`, `device_class`, `state_class` and `precision` are not defined.

- [ ] **Step 4: Implement**

Insert above the `#[cfg(test)]` block in `ha.rs`:

```rust
/// How a registry unit is published.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// A number, with Home Assistant's unit string, or `None` for a plain number.
    Number(Option<&'static str>),
    /// Text or a time. Not published.
    NotNumeric,
}

/// Every registry unit (`metrics/registry.toml`'s `[unit.*]` tables).
///
/// `None` is a unit nobody has mapped yet, and `every_registry_unit_is_mapped` fails on it,
/// so a new unit cannot be published wrongly by default.
pub fn unit(name: &str) -> Option<Unit> {
    Some(match name {
        "degF" => Unit::Number(Some("°F")),
        "mph" => Unit::Number(Some("mph")),
        "in" => Unit::Number(Some("in")),
        "inHg" => Unit::Number(Some("inHg")),
        "in_per_hour" => Unit::Number(Some("in/h")),
        "percent" => Unit::Number(Some("%")),
        "deg" => Unit::Number(Some("°")),
        "W_per_m2" => Unit::Number(Some("W/m²")),
        "J_per_m2" => Unit::Number(Some("J/m²")),
        "mm" => Unit::Number(Some("mm")),
        "mi" => Unit::Number(Some("mi")),
        "ppm" => Unit::Number(Some("ppm")),
        "ug_per_m3" => Unit::Number(Some("µg/m³")),
        "V" => Unit::Number(Some("V")),
        "cbar" => Unit::Number(Some("cbar")),
        "degree_days" => Unit::Number(Some("°F·d")),
        "aqi" | "count" | "code" | "index" | "unitless" | "state" => Unit::Number(None),
        "text" | "timestamp" | "ms_epoch" => Unit::NotNumeric,
        _ => return None,
    })
}

/// Home Assistant's `device_class`. With one set, Home Assistant converts to the owner's
/// preferred units, which is why millimetres and inches of snow show the same way.
pub fn device_class(unit: &str, key: &str) -> Option<&'static str> {
    match unit {
        "degF" => Some("temperature"),
        "percent" if key.starts_with("soil_hum") => Some("moisture"),
        "percent" if key.contains("hum") => Some("humidity"),
        "inHg" => Some("atmospheric_pressure"),
        "mph" => Some("wind_speed"),
        "in" if key.ends_with("_rain") => Some("precipitation"),
        "in_per_hour" => Some("precipitation_intensity"),
        "W_per_m2" => Some("irradiance"),
        "mm" | "mi" => Some("distance"),
        "V" => Some("voltage"),
        "ppm" if key.starts_with("co2") => Some("carbon_dioxide"),
        "ug_per_m3" if key.starts_with("pm25") => Some("pm25"),
        "ug_per_m3" if key.starts_with("pm10") => Some("pm10"),
        "aqi" => Some("aqi"),
        _ => None,
    }
}

/// Home Assistant's `state_class`: `total` for what accumulates through a day, a storm or a
/// year, `measurement` for the rest, and none for codes, which are not statistics.
pub fn state_class(unit: &str, key: &str) -> Option<&'static str> {
    match unit {
        "state" | "code" => None,
        "in" if key.ends_with("_rain") || key.ends_with("_et") => Some("total"),
        _ => Some("measurement"),
    }
}

/// `suggested_display_precision`. The registry has no precision of its own (plan,
/// departure 7).
pub fn precision(unit: &str) -> u8 {
    match unit {
        "percent" | "deg" | "aqi" | "ppm" | "count" | "state" | "code" | "index" | "mm"
        | "J_per_m2" => 0,
        "in" | "inHg" | "in_per_hour" | "V" => 2,
        _ => 1,
    }
}
```

- [ ] **Step 5: Run the tests to see them pass**

Run: `cargo test -p mw-output mqtt::ha`
Expected: 6 passed.

- [ ] **Step 6: Commit**

```bash
git add crates/mw-output/src/lib.rs crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/ha.rs
git commit -m "feat(mqtt): map registry units to Home Assistant"
```

---

### Task 3: Fields (`fields.rs`)

**Files:**
- Create: `crates/mw-output/src/mqtt/fields.rs`
- Modify: `crates/mw-output/src/mqtt.rs`

- [ ] **Step 1: Write the failing tests**

Add `pub mod fields;` to `mqtt.rs`. Create `crates/mw-output/src/mqtt/fields.rs`:

```rust
//! What a station advertises to Home Assistant: one [`Field`] per sensor.

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn seen(keys: &[&'static str]) -> BTreeSet<&'static str> {
        keys.iter().copied().collect()
    }

    fn names(fields: &[Field]) -> Vec<&'static str> {
        fields.iter().map(|f| f.name).collect()
    }

    #[test]
    fn a_davis_style_station() {
        let fields = advertised(&seen(&["out_temp", "out_humidity", "wind_speed", "day_rain"]));
        let names = names(&fields);
        for want in [
            "out_temp", "out_humidity", "wind_speed", "day_rain",
            "wind_gust", "temp_high_today", "temp_low_today", "wind_gust_today",
        ] {
            assert!(names.contains(&want), "{want} missing from {names:?}");
        }
        assert!(!names.iter().any(|n| n.starts_with("snow")));
    }

    #[test]
    fn rain_incremental_alone_still_gives_day_rain() {
        let names = names(&advertised(&seen(&["rain_incremental"])));
        assert_eq!(names, vec!["day_rain"]);
    }

    #[test]
    fn a_snow_gauge_gets_the_totals_and_a_disabled_distance() {
        let fields = advertised(&seen(&["snow_depth", "snow_distance"]));
        let names = names(&fields);
        for want in [
            "snow_depth", "snow_distance", "snow_depth_total", "snow_today", "snow_last24",
            "snow_last72", "snow_storm", "snow_season", "snowfall_rate",
        ] {
            assert!(names.contains(&want), "{want} missing from {names:?}");
        }
        let disabled: Vec<_> = fields.iter().filter(|f| !f.enabled).map(|f| f.name).collect();
        assert_eq!(disabled, vec!["snow_distance"]);
    }

    #[test]
    fn text_and_internal_metrics_are_never_advertised() {
        let names = names(&advertised(&seen(&["extra_text1", "tz", "date_utc"])));
        assert!(names.is_empty(), "{names:?}");
    }

    #[test]
    fn a_new_measurement_changes_the_advertised_set() {
        let before = names(&advertised(&seen(&["out_temp"])));
        let after = names(&advertised(&seen(&["out_temp", "rain_rate"])));
        assert_ne!(before, after);
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p mw-output mqtt::fields`
Expected: compile errors (`Field`, `advertised` not defined).

- [ ] **Step 3: Implement**

Insert above the tests in `fields.rs`:

```rust
use std::collections::BTreeSet;

use mw_types::{MetricKey, MetricMeta, METRICS};

use super::ha;

/// Registry metrics that are never sensors: a per-reading increment that `day_rain`
/// replaces, and two bookkeeping fields.
const EXCLUDED: &[&str] = &["rain_incremental", "date_utc", "tz"];

/// One sensor in the discovery message and one key in the state message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Field {
    /// The state message key, and the tail of `unique_id`. A registry key for a
    /// measurement, so Home Assistant's history survives upgrades.
    pub name: &'static str,
    /// The sensor's name in Home Assistant.
    pub label: &'static str,
    /// Home Assistant's unit string.
    pub unit: Option<&'static str>,
    /// Home Assistant's `device_class`.
    pub device_class: Option<&'static str>,
    /// Home Assistant's `state_class`.
    pub state_class: Option<&'static str>,
    /// `suggested_display_precision`.
    pub precision: u8,
    /// `enabled_by_default`. Only `snow_distance` starts disabled.
    pub enabled: bool,
    /// Where the value comes from.
    pub source: Source,
}

/// Where a field's value comes from on each tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The latest reading.
    Metric(MetricKey),
    /// The day-window rain sum if there is one, else the station's own `day_rain`.
    DayRain,
    /// The highest wind speed since the previous tick.
    WindGust,
    /// Today's highest outside temperature.
    TempHighToday,
    /// Today's lowest outside temperature.
    TempLowToday,
    /// Today's highest wind speed.
    WindGustToday,
    /// A `snow_totals_cache` figure, in inches.
    Snow(SnowPart),
}

/// The seven `snow_totals_cache` figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnowPart {
    /// `snowdepth`.
    Depth,
    /// `snowtoday`.
    Today,
    /// `snowlast24`.
    Last24,
    /// `snowlast72`.
    Last72,
    /// `snowstorm`.
    Storm,
    /// `snowseason`.
    Season,
    /// `snowfallrate`.
    Rate,
}

const fn derived(
    name: &'static str,
    label: &'static str,
    unit: &'static str,
    device_class: &'static str,
    state_class: &'static str,
    precision: u8,
    source: Source,
) -> Field {
    Field {
        name,
        label,
        unit: Some(unit),
        device_class: Some(device_class),
        state_class: Some(state_class),
        precision,
        enabled: true,
        source,
    }
}

const WIND_GUST: Field =
    derived("wind_gust", "Wind gust", "mph", "wind_speed", "measurement", 1, Source::WindGust);
const TEMP_HIGH_TODAY: Field = derived(
    "temp_high_today", "High temperature today", "°F", "temperature", "measurement", 1,
    Source::TempHighToday,
);
const TEMP_LOW_TODAY: Field = derived(
    "temp_low_today", "Low temperature today", "°F", "temperature", "measurement", 1,
    Source::TempLowToday,
);
const WIND_GUST_TODAY: Field = derived(
    "wind_gust_today", "Peak gust today", "mph", "wind_speed", "measurement", 1,
    Source::WindGustToday,
);

const SNOW_TOTALS: [Field; 7] = [
    derived("snow_depth_total", "Snow depth (reported)", "in", "distance", "measurement", 1,
        Source::Snow(SnowPart::Depth)),
    derived("snow_today", "Snowfall today", "in", "precipitation", "total", 1,
        Source::Snow(SnowPart::Today)),
    derived("snow_last24", "Snowfall, last 24 hours", "in", "precipitation", "total", 1,
        Source::Snow(SnowPart::Last24)),
    derived("snow_last72", "Snowfall, last 72 hours", "in", "precipitation", "total", 1,
        Source::Snow(SnowPart::Last72)),
    derived("snow_storm", "Snowfall this storm", "in", "precipitation", "total", 1,
        Source::Snow(SnowPart::Storm)),
    derived("snow_season", "Snowfall this season", "in", "precipitation", "total", 1,
        Source::Snow(SnowPart::Season)),
    derived("snowfall_rate", "Snowfall rate", "in/h", "precipitation_intensity",
        "measurement", 1, Source::Snow(SnowPart::Rate)),
];

/// A registry metric as a sensor, or `None` if it is never published.
pub fn measurement(meta: &'static MetricMeta) -> Option<Field> {
    if EXCLUDED.contains(&meta.name) {
        return None;
    }
    let ha::Unit::Number(unit) = ha::unit(meta.unit)? else {
        return None;
    };
    let source = if meta.name == "day_rain" {
        Source::DayRain
    } else {
        Source::Metric(meta.key)
    };
    Some(Field {
        name: meta.name,
        label: meta.label,
        unit,
        device_class: ha::device_class(meta.unit, meta.name),
        state_class: ha::state_class(meta.unit, meta.name),
        precision: ha::precision(meta.unit),
        enabled: meta.name != "snow_distance",
        source,
    })
}

/// Every field a station with these reported metrics advertises, measurements in registry
/// order and then the derived fields.
pub fn advertised(seen: &BTreeSet<&'static str>) -> Vec<Field> {
    let has = |key: &str| seen.contains(key);
    let mut out: Vec<Field> = METRICS
        .iter()
        .filter(|m| has(m.name))
        .filter_map(measurement)
        .collect();
    if has("rain_incremental") && !has("day_rain") {
        out.extend(METRICS.iter().filter(|m| m.name == "day_rain").filter_map(measurement));
    }
    if has("wind_speed") {
        out.push(WIND_GUST);
    }
    if has("out_temp") {
        out.push(TEMP_HIGH_TODAY);
        out.push(TEMP_LOW_TODAY);
    }
    if has("wind_speed") {
        out.push(WIND_GUST_TODAY);
    }
    if has("snow_depth") {
        out.extend(SNOW_TOTALS);
    }
    out
}
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test -p mw-output mqtt::fields`
Expected: 5 passed. If `cargo fmt` later reflows the `derived(...)` calls, accept its layout.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/fields.rs
git commit -m "feat(mqtt): fields a station advertises"
```

---

### Task 4: The per-station accumulator (`board.rs`)

**Files:**
- Create: `crates/mw-output/src/mqtt/board.rs`
- Modify: `crates/mw-output/src/mqtt.rs`

- [ ] **Step 1: Write the failing tests**

Add `pub mod board;` to `mqtt.rs`. Create `crates/mw-output/src/mqtt/board.rs`:

```rust
//! One station's running state between ticks: the latest reading, the gust since the last
//! tick, today's high, low and peak gust, and when the station last spoke.

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use mw_types::Reading;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).single().expect("valid instant")
    }

    fn reading(time: DateTime<Utc>, temp: Option<f32>, wind: Option<f32>) -> Arc<Reading> {
        Arc::new(Reading { time, out_temp: temp, wind_speed: wind, ..Reading::default() })
    }

    fn denver() -> Option<Zone> {
        Some(Zone::new("America/Denver").expect("a zone"))
    }

    #[test]
    fn gust_is_the_highest_wind_since_the_last_tick_and_resets() {
        let mut b = StationBoard::default();
        let t = at(2026, 6, 1, 12, 0);
        for (i, w) in [6.0, 18.0, 9.0].into_iter().enumerate() {
            let when = t + chrono::Duration::seconds(i64::try_from(i).expect("small"));
            b.fold(&reading(when, None, Some(w)), when, None);
        }
        assert_eq!(b.take_tick(t, None).gust, Some(18.0));
        // Nothing new since: the gust falls back to the latest wind speed, not the old max.
        assert_eq!(b.take_tick(t, None).gust, Some(9.0));
    }

    #[test]
    fn daily_figures_reset_at_local_midnight_across_a_dst_change() {
        // America/Denver moves to MDT at 2026-03-08 09:00 UTC.
        let mut b = StationBoard::default();
        let z = denver();
        // 23:30 MST on the 7th.
        b.fold(&reading(at(2026, 3, 8, 6, 30), Some(30.0), Some(5.0)), at(2026, 3, 8, 6, 30), z);
        // 00:30 MST on the 8th: a new day.
        b.fold(&reading(at(2026, 3, 8, 7, 30), Some(40.0), Some(7.0)), at(2026, 3, 8, 7, 30), z);
        // 23:30 MDT on the 8th: still the 8th, although it is 05:30 UTC on the 9th.
        b.fold(&reading(at(2026, 3, 9, 5, 30), Some(50.0), Some(3.0)), at(2026, 3, 9, 5, 30), z);
        let tick = b.take_tick(at(2026, 3, 9, 5, 45), z);
        assert_eq!((tick.high, tick.low, tick.gust_today), (Some(50.0), Some(40.0), Some(7.0)));
        // 00:30 MDT on the 9th is 06:30 UTC; a fixed MST offset would still say the 8th.
        let tick = b.take_tick(at(2026, 3, 9, 6, 30), z);
        assert_eq!((tick.high, tick.low, tick.gust_today), (None, None, None));
    }

    #[test]
    fn a_late_reading_from_yesterday_does_not_touch_today() {
        let mut b = StationBoard::default();
        b.fold(&reading(at(2026, 6, 2, 12, 0), Some(70.0), None), at(2026, 6, 2, 12, 0), None);
        b.fold(&reading(at(2026, 6, 1, 23, 0), Some(90.0), None), at(2026, 6, 2, 12, 1), None);
        let tick = b.take_tick(at(2026, 6, 2, 12, 2), None);
        assert_eq!(tick.high, Some(70.0));
        let latest = tick.latest.expect("a reading");
        assert_eq!(latest.out_temp, Some(70.0), "an older reading is not the latest");
    }

    #[test]
    fn a_station_goes_stale_after_silence_and_back_on_the_next_reading() {
        let mut b = StationBoard::default();
        let t = at(2026, 6, 1, 12, 0);
        let five_min = Duration::from_secs(300);
        assert!(b.is_stale(t, five_min), "a station that never reported is not online");
        b.fold(&reading(t, Some(1.0), None), t, None);
        assert!(!b.is_stale(t + chrono::Duration::seconds(299), five_min));
        assert!(b.is_stale(t + chrono::Duration::seconds(301), five_min));
        let later = t + chrono::Duration::seconds(400);
        b.fold(&reading(later, Some(1.0), None), later, None);
        assert!(!b.is_stale(later, five_min));
    }

    #[test]
    fn seen_grows_with_each_new_measurement() {
        let mut b = StationBoard::default();
        let t = at(2026, 6, 1, 12, 0);
        b.fold(&reading(t, Some(1.0), None), t, None);
        assert!(b.seen().contains("out_temp"));
        assert!(!b.seen().contains("wind_speed"));
        b.fold(&reading(t, None, Some(3.0)), t, None);
        assert!(b.seen().contains("wind_speed"));
        assert!(b.seen().contains("out_temp"), "seen never shrinks");
    }

    #[test]
    fn seeding_fills_today_and_the_latest_reading() {
        let mut b = StationBoard::default();
        let now = at(2026, 6, 1, 12, 0);
        let stored = Reading { time: now - chrono::Duration::minutes(3), out_temp: Some(60.0),
            ..Reading::default() };
        b.seed_latest(stored);
        b.seed_today(local_date(None, now), Some(72.0), Some(48.0), Some(21.0));
        let tick = b.take_tick(now, None);
        assert_eq!((tick.high, tick.low, tick.gust_today), (Some(72.0), Some(48.0), Some(21.0)));
        assert!(b.seen().contains("out_temp"));
        assert!(!b.is_stale(now, Duration::from_secs(300)));
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p mw-output mqtt::board`
Expected: compile errors (`StationBoard` not defined).

- [ ] **Step 3: Implement**

Insert above the tests in `board.rs`:

```rust
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use mw_component::{LocalTime, Zone};
use mw_types::{MetricKey, Reading, METRICS};

/// The station's calendar date at `at`: in its own zone (service-architecture Decision 24),
/// or UTC for a station with none.
pub fn local_date(zone: Option<Zone>, at: DateTime<Utc>) -> NaiveDate {
    zone.map_or_else(|| at.date_naive(), |z| z.date_of(at))
}

/// The instant the station's current day began.
pub fn start_of_day(zone: Option<Zone>, now: DateTime<Utc>) -> DateTime<Utc> {
    match zone {
        Some(z) => z.at(z.date_of(now), LocalTime::MIDNIGHT).unwrap_or(now),
        None => now.date_naive().and_hms_opt(0, 0, 0).map_or(now, |t| t.and_utc()),
    }
}

/// What one tick sends for a station.
#[derive(Debug, Clone, Default)]
pub struct Tick {
    /// The newest reading.
    pub latest: Option<Arc<Reading>>,
    /// The highest wind speed since the previous tick, else the latest wind speed.
    pub gust: Option<f64>,
    /// Today's high temperature.
    pub high: Option<f64>,
    /// Today's low temperature.
    pub low: Option<f64>,
    /// Today's peak gust.
    pub gust_today: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Day {
    date: NaiveDate,
    high: Option<f64>,
    low: Option<f64>,
    gust: Option<f64>,
}

impl Day {
    fn new(date: NaiveDate) -> Self {
        Self { date, high: None, low: None, gust: None }
    }
}

/// One station's running state.
#[derive(Debug, Default)]
pub struct StationBoard {
    seen: BTreeSet<&'static str>,
    latest: Option<Arc<Reading>>,
    last_reading_at: Option<DateTime<Utc>>,
    gust: Option<f64>,
    day: Option<Day>,
}

fn higher(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

fn lower(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

impl StationBoard {
    /// Take in one reading. `received_at` decides staleness; the reading's own `time`
    /// decides which day it belongs to.
    pub fn fold(&mut self, reading: &Arc<Reading>, received_at: DateTime<Utc>, zone: Option<Zone>) {
        self.note_metrics(reading);
        let wind = reading.get(MetricKey::WindSpeed);
        self.gust = higher(self.gust, wind);
        if let Some(day) = self.day_for(local_date(zone, reading.time)) {
            let temp = reading.get(MetricKey::OutTemp);
            day.high = higher(day.high, temp);
            day.low = lower(day.low, temp);
            day.gust = higher(day.gust, wind);
        }
        if self.latest.as_ref().is_none_or(|l| l.time <= reading.time) {
            self.latest = Some(Arc::clone(reading));
        }
        self.last_reading_at = higher_time(self.last_reading_at, received_at);
    }

    /// Start from the station's most recent stored reading.
    pub fn seed_latest(&mut self, reading: Reading) {
        if self.latest.is_some() {
            return;
        }
        let reading = Arc::new(reading);
        self.note_metrics(&reading);
        self.last_reading_at = higher_time(self.last_reading_at, reading.time);
        self.latest = Some(reading);
    }

    /// Start today's figures from what the database already holds for today.
    pub fn seed_today(
        &mut self,
        date: NaiveDate,
        high: Option<f64>,
        low: Option<f64>,
        gust: Option<f64>,
    ) {
        if let Some(day) = self.day_for(date) {
            day.high = higher(day.high, high);
            day.low = lower(day.low, low);
            day.gust = higher(day.gust, gust);
        }
    }

    /// What to send now. Resets the gust, and rolls the day over at local midnight even if
    /// no reading has arrived since.
    pub fn take_tick(&mut self, now: DateTime<Utc>, zone: Option<Zone>) -> Tick {
        let today = local_date(zone, now);
        if self.day.is_some_and(|d| d.date < today) {
            self.day = Some(Day::new(today));
        }
        let day = self.day.filter(|d| d.date == today);
        let wind_now = self.latest.as_ref().and_then(|r| r.get(MetricKey::WindSpeed));
        Tick {
            latest: self.latest.clone(),
            gust: self.gust.take().or(wind_now),
            high: day.and_then(|d| d.high),
            low: day.and_then(|d| d.low),
            gust_today: day.and_then(|d| d.gust),
        }
    }

    /// Registry keys this station has reported a value for. Never shrinks.
    pub fn seen(&self) -> &BTreeSet<&'static str> {
        &self.seen
    }

    /// Whether the station has been silent for longer than `stale_after`.
    pub fn is_stale(&self, now: DateTime<Utc>, stale_after: Duration) -> bool {
        let limit = chrono::Duration::from_std(stale_after).unwrap_or(chrono::Duration::MAX);
        self.last_reading_at.is_none_or(|at| now - at > limit)
    }

    fn note_metrics(&mut self, reading: &Reading) {
        for meta in METRICS.iter() {
            if reading.get(meta.key).is_some() {
                self.seen.insert(meta.name);
            }
        }
    }

    /// Today's figures for a reading dated `date`: a later date starts a new day, an
    /// earlier one is a late reading and touches nothing.
    fn day_for(&mut self, date: NaiveDate) -> Option<&mut Day> {
        match self.day {
            Some(d) if d.date > date => return None,
            Some(d) if d.date == date => {}
            _ => self.day = Some(Day::new(date)),
        }
        self.day.as_mut()
    }
}

fn higher_time(a: Option<DateTime<Utc>>, b: DateTime<Utc>) -> Option<DateTime<Utc>> {
    Some(a.map_or(b, |a| a.max(b)))
}
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test -p mw-output mqtt::board`
Expected: 6 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/board.rs
git commit -m "feat(mqtt): per-station accumulator with daily figures and staleness"
```

---

### Task 5: Settings and topics (`settings.rs`)

**Files:**
- Create: `crates/mw-output/src/mqtt/settings.rs`
- Modify: `crates/mw-output/src/mqtt.rs`

- [ ] **Step 1: Write the failing tests**

Add `pub mod settings;` and `pub use settings::{MqttSettings, RawSettings, Topics};` to `mqtt.rs`. Create `settings.rs`:

```rust
//! The output's settings, with the spec's defaults applied, and its topic names.

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(host: &str) -> RawSettings {
        RawSettings { host: host.to_string(), ..RawSettings::default() }
    }

    #[test]
    fn defaults() {
        let s = MqttSettings::from_raw(raw(" homeassistant.local "));
        assert_eq!(s.host, "homeassistant.local");
        assert_eq!(s.port, 1883);
        assert_eq!(s.interval, Duration::from_secs(30));
        assert_eq!(s.stale_after, Duration::from_secs(300));
        assert_eq!(s.topics.prefix, "modernweather");
        assert_eq!(s.topics.discovery, "homeassistant");
    }

    #[test]
    fn tls_defaults_to_8883_and_the_interval_has_a_floor() {
        let s = MqttSettings::from_raw(RawSettings {
            tls: true,
            interval_seconds: Some(1),
            ..raw("broker")
        });
        assert_eq!(s.port, 8883);
        assert_eq!(s.interval, Duration::from_secs(5));
    }

    #[test]
    fn a_password_without_a_username_is_dropped() {
        let s = MqttSettings::from_raw(RawSettings {
            username: Some("  ".into()),
            password: Some(SecretString::from("x".to_string())),
            ..raw("broker")
        });
        assert!(s.username.is_none());
        assert!(s.password.is_none());
    }

    #[test]
    fn topics() {
        let t = Topics { prefix: "modernweather".into(), discovery: "homeassistant".into() };
        assert_eq!(t.state(3), "modernweather/3/state");
        assert_eq!(t.availability(3), "modernweather/3/availability");
        assert_eq!(t.status(), "modernweather/status");
        assert_eq!(t.discovery(3), "homeassistant/device/modernweather_3/config");
        assert_eq!(t.discovery_wildcard(), "homeassistant/device/+/config");
        assert_eq!(t.home_assistant_status(), "homeassistant/status");
        assert_eq!(t.station_of_discovery("homeassistant/device/modernweather_12/config"), Some(12));
        assert_eq!(t.station_of_discovery("homeassistant/device/other_12/config"), None);
        assert_eq!(t.station_of_discovery("homeassistant/device/modernweather_x/config"), None);
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p mw-output mqtt::settings`
Expected: compile errors.

- [ ] **Step 3: Implement**

Insert above the tests:

```rust
use std::time::Duration;

use secrecy::SecretString;

/// Port without TLS.
pub const DEFAULT_PORT: u16 = 1883;
/// Port with TLS.
pub const DEFAULT_TLS_PORT: u16 = 8883;
/// How often the state is sent.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(30);
/// The shortest interval allowed.
pub const MIN_INTERVAL: Duration = Duration::from_secs(5);
/// Silence before a station is marked offline.
pub const DEFAULT_STALE_AFTER: Duration = Duration::from_secs(300);
/// ModernWeather's own topics.
pub const DEFAULT_TOPIC_PREFIX: &str = "modernweather";
/// Home Assistant's discovery prefix.
pub const DEFAULT_DISCOVERY_PREFIX: &str = "homeassistant";

/// The stored settings as they come out of the configuration, before defaults.
#[derive(Debug, Clone, Default)]
pub struct RawSettings {
    /// `mqtt_output.host`.
    pub host: String,
    /// `mqtt_output.port`.
    pub port: Option<i64>,
    /// `mqtt_output.tls`.
    pub tls: bool,
    /// `mqtt_output.username`.
    pub username: Option<String>,
    /// `mqtt_output.password`.
    pub password: Option<SecretString>,
    /// `mqtt_output.interval_seconds`.
    pub interval_seconds: Option<i64>,
    /// `mqtt_output.stale_after_seconds`.
    pub stale_after_seconds: Option<i64>,
    /// `mqtt_output.topic_prefix`.
    pub topic_prefix: Option<String>,
    /// `mqtt_output.discovery_prefix`.
    pub discovery_prefix: Option<String>,
}

/// Topic names.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Topics {
    /// ModernWeather's prefix.
    pub prefix: String,
    /// Home Assistant's discovery prefix.
    pub discovery: String,
}

impl Topics {
    /// One station's state message.
    pub fn state(&self, station: i64) -> String {
        format!("{}/{station}/state", self.prefix)
    }

    /// One station's `online` / `offline`.
    pub fn availability(&self, station: i64) -> String {
        format!("{}/{station}/availability", self.prefix)
    }

    /// ModernWeather's own `online` / `offline`, and the last will.
    pub fn status(&self) -> String {
        format!("{}/status", self.prefix)
    }

    /// One station's discovery message.
    pub fn discovery(&self, station: i64) -> String {
        format!("{}/device/modernweather_{station}/config", self.discovery)
    }

    /// Every device's discovery message, to find ones to remove.
    pub fn discovery_wildcard(&self) -> String {
        format!("{}/device/+/config", self.discovery)
    }

    /// Home Assistant's own `online` / `offline`.
    pub fn home_assistant_status(&self) -> String {
        format!("{}/status", self.discovery)
    }

    /// The station id in one of ModernWeather's discovery topics.
    pub fn station_of_discovery(&self, topic: &str) -> Option<i64> {
        topic
            .strip_prefix(self.discovery.as_str())?
            .strip_prefix("/device/modernweather_")?
            .strip_suffix("/config")?
            .parse()
            .ok()
    }
}

/// The output's settings, defaults applied.
#[derive(Debug, Clone)]
pub struct MqttSettings {
    /// Broker host.
    pub host: String,
    /// Broker port.
    pub port: u16,
    /// Whether to use TLS.
    pub tls: bool,
    /// Username, if the broker wants one.
    pub username: Option<String>,
    /// Password. Only kept with a username.
    pub password: Option<SecretString>,
    /// How often the state is sent.
    pub interval: Duration,
    /// Silence before a station is marked offline.
    pub stale_after: Duration,
    /// Topic names.
    pub topics: Topics,
}

fn seconds(value: Option<i64>) -> Option<Duration> {
    value
        .and_then(|s| u64::try_from(s).ok())
        .filter(|s| *s > 0)
        .map(Duration::from_secs)
}

fn or_default(value: Option<String>, default: &str) -> String {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

impl MqttSettings {
    /// Apply the defaults.
    pub fn from_raw(raw: RawSettings) -> Self {
        let port = raw
            .port
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0)
            .unwrap_or(if raw.tls { DEFAULT_TLS_PORT } else { DEFAULT_PORT });
        let username = raw.username.filter(|u| !u.trim().is_empty());
        let password = if username.is_some() { raw.password } else { None };
        Self {
            host: raw.host.trim().to_string(),
            port,
            tls: raw.tls,
            username,
            password,
            interval: seconds(raw.interval_seconds).unwrap_or(DEFAULT_INTERVAL).max(MIN_INTERVAL),
            stale_after: seconds(raw.stale_after_seconds).unwrap_or(DEFAULT_STALE_AFTER),
            topics: Topics {
                prefix: or_default(raw.topic_prefix, DEFAULT_TOPIC_PREFIX),
                discovery: or_default(raw.discovery_prefix, DEFAULT_DISCOVERY_PREFIX),
            },
        }
    }
}
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test -p mw-output mqtt::settings`
Expected: 4 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/settings.rs
git commit -m "feat(mqtt): settings, defaults and topic names"
```

---

### Task 6: The state message (`state.rs`)

**Files:**
- Create: `crates/mw-output/src/mqtt/state.rs`
- Modify: `crates/mw-output/src/mqtt.rs`

- [ ] **Step 1: Write the failing tests**

Add `pub mod state;` to `mqtt.rs`. Create `state.rs`:

```rust
//! The state message: one JSON object per station per tick.

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use mw_types::Reading;

    use crate::mqtt::fields::advertised;

    fn davis() -> Vec<Field> {
        let seen: BTreeSet<&'static str> =
            ["out_temp", "out_humidity", "wind_speed", "day_rain"].into_iter().collect();
        advertised(&seen)
    }

    #[test]
    fn exactly_the_advertised_fields_with_null_for_missing() {
        let fields = davis();
        let tick = Tick {
            latest: Some(Arc::new(Reading {
                out_temp: Some(41.2),
                wind_speed: Some(6.0),
                ..Reading::default()
            })),
            gust: Some(18.0),
            high: Some(44.8),
            low: None,
            gust_today: Some(27.0),
        };
        let v = Values { tick: &tick, day_rain_window: None, snow: None };
        let msg = message(&fields, &v);
        let obj = msg.as_object().expect("an object");

        let keys: BTreeSet<&str> = obj.keys().map(String::as_str).collect();
        let want: BTreeSet<&str> = fields.iter().map(|f| f.name).collect();
        assert_eq!(keys, want);

        assert_eq!(obj["out_temp"], serde_json::json!(41.2), "f32 noise is tidied away");
        assert_eq!(obj["wind_gust"], serde_json::json!(18.0));
        assert_eq!(obj["temp_high_today"], serde_json::json!(44.8));
        assert!(obj["out_humidity"].is_null());
        assert!(obj["temp_low_today"].is_null());
        assert!(obj["day_rain"].is_null());
    }

    #[test]
    fn day_rain_prefers_the_window_then_the_reading() {
        let fields = davis();
        let tick = Tick {
            latest: Some(Arc::new(Reading { day_rain: Some(0.12), ..Reading::default() })),
            ..Tick::default()
        };
        let from_reading = message(&fields, &Values { tick: &tick, day_rain_window: None, snow: None });
        assert_eq!(from_reading["day_rain"], serde_json::json!(0.12));
        let from_window =
            message(&fields, &Values { tick: &tick, day_rain_window: Some(0.3), snow: None });
        assert_eq!(from_window["day_rain"], serde_json::json!(0.3));
    }

    #[test]
    fn snow_totals_come_from_the_cache() {
        let seen: BTreeSet<&'static str> = ["snow_depth"].into_iter().collect();
        let fields = advertised(&seen);
        let totals = SnowTotals {
            computed_at: chrono::Utc::now(),
            depth: 4.7,
            today: 1.4,
            last24: 2.1,
            last72: 4.7,
            season: 31.0,
            storm: 4.7,
            fall_rate: 0.3,
        };
        let tick = Tick::default();
        let msg = message(&fields, &Values { tick: &tick, day_rain_window: None, snow: Some(&totals) });
        assert_eq!(msg["snow_today"], serde_json::json!(1.4));
        assert_eq!(msg["snowfall_rate"], serde_json::json!(0.3));
        assert!(msg["snow_depth"].is_null(), "no live reading yet");
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p mw-output mqtt::state`
Expected: compile errors.

- [ ] **Step 3: Implement**

Insert above the tests:

```rust
use mw_component::SnowTotals;
use mw_types::MetricKey;
use serde_json::{Map, Value};

use super::board::Tick;
use super::fields::{Field, SnowPart, Source};

/// Everything one station's state message is built from.
#[derive(Debug, Clone, Copy)]
pub struct Values<'a> {
    /// The board's tick.
    pub tick: &'a Tick,
    /// Today's rain from the window rollup, for stations that report increments.
    pub day_rain_window: Option<f64>,
    /// `snow_totals_cache`, for snow gauges.
    pub snow: Option<&'a SnowTotals>,
}

/// Round away `f32`-to-`f64` noise: 41.2_f32 is 41.20000076293945 as an `f64`.
fn tidy(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

fn value(field: &Field, v: &Values<'_>) -> Option<f64> {
    let latest = |key: MetricKey| v.tick.latest.as_ref().and_then(|r| r.get(key));
    match field.source {
        Source::Metric(key) => latest(key),
        Source::DayRain => v.day_rain_window.or_else(|| latest(MetricKey::DayRain)),
        Source::WindGust => v.tick.gust,
        Source::TempHighToday => v.tick.high,
        Source::TempLowToday => v.tick.low,
        Source::WindGustToday => v.tick.gust_today,
        Source::Snow(part) => v.snow.map(|t| {
            f64::from(match part {
                SnowPart::Depth => t.depth,
                SnowPart::Today => t.today,
                SnowPart::Last24 => t.last24,
                SnowPart::Last72 => t.last72,
                SnowPart::Storm => t.storm,
                SnowPart::Season => t.season,
                SnowPart::Rate => t.fall_rate,
            })
        }),
    }
}

/// The state message. Every advertised field is present; a missing value is `null`, which
/// Home Assistant shows as *unknown*.
pub fn message(fields: &[Field], v: &Values<'_>) -> Value {
    let mut map = Map::new();
    for field in fields {
        let x = value(field, v).filter(|x| x.is_finite()).map(tidy);
        map.insert(field.name.to_string(), x.map_or(Value::Null, Value::from));
    }
    Value::Object(map)
}
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test -p mw-output mqtt::state`
Expected: 3 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/state.rs
git commit -m "feat(mqtt): the state message"
```

---

### Task 7: The discovery message (`discovery.rs`) with golden fixtures

**Files:**
- Create: `crates/mw-output/src/mqtt/discovery.rs`
- Create: `crates/mw-output/src/mqtt/fixtures/discovery-davis.json`
- Create: `crates/mw-output/src/mqtt/fixtures/discovery-snowgauge.json`
- Modify: `crates/mw-output/src/mqtt.rs`

- [ ] **Step 1: Write the fixtures**

`crates/mw-output/src/mqtt/fixtures/discovery-davis.json`:

```json
{
  "device": {
    "identifiers": ["modernweather_3"],
    "name": "Backyard",
    "manufacturer": "ModernWeather",
    "model": "davis",
    "sw_version": "1.2.3"
  },
  "origin": {
    "name": "ModernWeather",
    "sw_version": "1.2.3",
    "support_url": "https://github.com/chrissnell/modernweather"
  },
  "state_topic": "modernweather/3/state",
  "availability": [
    { "topic": "modernweather/status" },
    { "topic": "modernweather/3/availability" }
  ],
  "availability_mode": "all",
  "qos": 1,
  "components": {
    "modernweather_3_out_temp": {
      "platform": "sensor", "unique_id": "modernweather_3_out_temp", "name": "Temperature",
      "unit_of_measurement": "°F", "device_class": "temperature", "state_class": "measurement",
      "suggested_display_precision": 1, "value_template": "{{ value_json.out_temp }}"
    },
    "modernweather_3_out_humidity": {
      "platform": "sensor", "unique_id": "modernweather_3_out_humidity", "name": "Humidity",
      "unit_of_measurement": "%", "device_class": "humidity", "state_class": "measurement",
      "suggested_display_precision": 0, "value_template": "{{ value_json.out_humidity }}"
    },
    "modernweather_3_barometer": {
      "platform": "sensor", "unique_id": "modernweather_3_barometer", "name": "Pressure",
      "unit_of_measurement": "inHg", "device_class": "atmospheric_pressure",
      "state_class": "measurement", "suggested_display_precision": 2,
      "value_template": "{{ value_json.barometer }}"
    },
    "modernweather_3_wind_speed": {
      "platform": "sensor", "unique_id": "modernweather_3_wind_speed", "name": "Wind speed",
      "unit_of_measurement": "mph", "device_class": "wind_speed", "state_class": "measurement",
      "suggested_display_precision": 1, "value_template": "{{ value_json.wind_speed }}"
    },
    "modernweather_3_wind_dir": {
      "platform": "sensor", "unique_id": "modernweather_3_wind_dir", "name": "Wind direction",
      "unit_of_measurement": "°", "state_class": "measurement",
      "suggested_display_precision": 0, "value_template": "{{ value_json.wind_dir }}"
    },
    "modernweather_3_rain_rate": {
      "platform": "sensor", "unique_id": "modernweather_3_rain_rate", "name": "Rain rate",
      "unit_of_measurement": "in/h", "device_class": "precipitation_intensity",
      "state_class": "measurement", "suggested_display_precision": 2,
      "value_template": "{{ value_json.rain_rate }}"
    },
    "modernweather_3_day_rain": {
      "platform": "sensor", "unique_id": "modernweather_3_day_rain", "name": "Rainfall today",
      "unit_of_measurement": "in", "device_class": "precipitation", "state_class": "total",
      "suggested_display_precision": 2, "value_template": "{{ value_json.day_rain }}"
    },
    "modernweather_3_wind_gust": {
      "platform": "sensor", "unique_id": "modernweather_3_wind_gust", "name": "Wind gust",
      "unit_of_measurement": "mph", "device_class": "wind_speed", "state_class": "measurement",
      "suggested_display_precision": 1, "value_template": "{{ value_json.wind_gust }}"
    },
    "modernweather_3_temp_high_today": {
      "platform": "sensor", "unique_id": "modernweather_3_temp_high_today",
      "name": "High temperature today", "unit_of_measurement": "°F",
      "device_class": "temperature", "state_class": "measurement",
      "suggested_display_precision": 1, "value_template": "{{ value_json.temp_high_today }}"
    },
    "modernweather_3_temp_low_today": {
      "platform": "sensor", "unique_id": "modernweather_3_temp_low_today",
      "name": "Low temperature today", "unit_of_measurement": "°F",
      "device_class": "temperature", "state_class": "measurement",
      "suggested_display_precision": 1, "value_template": "{{ value_json.temp_low_today }}"
    },
    "modernweather_3_wind_gust_today": {
      "platform": "sensor", "unique_id": "modernweather_3_wind_gust_today",
      "name": "Peak gust today", "unit_of_measurement": "mph", "device_class": "wind_speed",
      "state_class": "measurement", "suggested_display_precision": 1,
      "value_template": "{{ value_json.wind_gust_today }}"
    }
  }
}
```

`crates/mw-output/src/mqtt/fixtures/discovery-snowgauge.json`:

```json
{
  "device": {
    "identifiers": ["modernweather_7"],
    "name": "Summit snow stake",
    "manufacturer": "ModernWeather",
    "model": "snowgauge",
    "sw_version": "1.2.3",
    "configuration_url": "https://snow.example.org/"
  },
  "origin": {
    "name": "ModernWeather",
    "sw_version": "1.2.3",
    "support_url": "https://github.com/chrissnell/modernweather"
  },
  "state_topic": "modernweather/7/state",
  "availability": [
    { "topic": "modernweather/status" },
    { "topic": "modernweather/7/availability" }
  ],
  "availability_mode": "all",
  "qos": 1,
  "components": {
    "modernweather_7_snow_distance": {
      "platform": "sensor", "unique_id": "modernweather_7_snow_distance",
      "name": "Snow sensor distance", "unit_of_measurement": "mm", "device_class": "distance",
      "state_class": "measurement", "suggested_display_precision": 0,
      "value_template": "{{ value_json.snow_distance }}", "enabled_by_default": false
    },
    "modernweather_7_snow_depth": {
      "platform": "sensor", "unique_id": "modernweather_7_snow_depth", "name": "Snow depth",
      "unit_of_measurement": "mm", "device_class": "distance", "state_class": "measurement",
      "suggested_display_precision": 0, "value_template": "{{ value_json.snow_depth }}"
    },
    "modernweather_7_snow_depth_total": {
      "platform": "sensor", "unique_id": "modernweather_7_snow_depth_total",
      "name": "Snow depth (reported)", "unit_of_measurement": "in", "device_class": "distance",
      "state_class": "measurement", "suggested_display_precision": 1,
      "value_template": "{{ value_json.snow_depth_total }}"
    },
    "modernweather_7_snow_today": {
      "platform": "sensor", "unique_id": "modernweather_7_snow_today", "name": "Snowfall today",
      "unit_of_measurement": "in", "device_class": "precipitation", "state_class": "total",
      "suggested_display_precision": 1, "value_template": "{{ value_json.snow_today }}"
    },
    "modernweather_7_snow_last24": {
      "platform": "sensor", "unique_id": "modernweather_7_snow_last24",
      "name": "Snowfall, last 24 hours", "unit_of_measurement": "in",
      "device_class": "precipitation", "state_class": "total",
      "suggested_display_precision": 1, "value_template": "{{ value_json.snow_last24 }}"
    },
    "modernweather_7_snow_last72": {
      "platform": "sensor", "unique_id": "modernweather_7_snow_last72",
      "name": "Snowfall, last 72 hours", "unit_of_measurement": "in",
      "device_class": "precipitation", "state_class": "total",
      "suggested_display_precision": 1, "value_template": "{{ value_json.snow_last72 }}"
    },
    "modernweather_7_snow_storm": {
      "platform": "sensor", "unique_id": "modernweather_7_snow_storm",
      "name": "Snowfall this storm", "unit_of_measurement": "in",
      "device_class": "precipitation", "state_class": "total",
      "suggested_display_precision": 1, "value_template": "{{ value_json.snow_storm }}"
    },
    "modernweather_7_snow_season": {
      "platform": "sensor", "unique_id": "modernweather_7_snow_season",
      "name": "Snowfall this season", "unit_of_measurement": "in",
      "device_class": "precipitation", "state_class": "total",
      "suggested_display_precision": 1, "value_template": "{{ value_json.snow_season }}"
    },
    "modernweather_7_snowfall_rate": {
      "platform": "sensor", "unique_id": "modernweather_7_snowfall_rate",
      "name": "Snowfall rate", "unit_of_measurement": "in/h",
      "device_class": "precipitation_intensity", "state_class": "measurement",
      "suggested_display_precision": 1, "value_template": "{{ value_json.snowfall_rate }}"
    }
  }
}
```

- [ ] **Step 2: Write the failing tests**

Add `pub mod discovery;` to `mqtt.rs`. Create `discovery.rs`:

```rust
//! The device discovery message: one per station, Home Assistant's device-based format.

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    use crate::mqtt::fields::advertised;

    fn topics() -> Topics {
        Topics { prefix: "modernweather".into(), discovery: "homeassistant".into() }
    }

    fn golden(text: &str) -> Value {
        serde_json::from_str(text).expect("the fixture is JSON")
    }

    #[test]
    fn a_davis_style_station() {
        let seen: BTreeSet<&'static str> = [
            "out_temp", "out_humidity", "barometer", "wind_speed", "wind_dir", "rain_rate",
            "day_rain",
        ]
        .into_iter()
        .collect();
        let device = Device { id: 3, name: "Backyard", model: "davis", page: None, version: "1.2.3" };
        let got = message(&topics(), &device, &advertised(&seen));
        assert_eq!(got, golden(include_str!("fixtures/discovery-davis.json")));
    }

    #[test]
    fn a_snow_gauge() {
        let seen: BTreeSet<&'static str> = ["snow_depth", "snow_distance"].into_iter().collect();
        let device = Device {
            id: 7,
            name: "Summit snow stake",
            model: "snowgauge",
            page: Some("https://snow.example.org/"),
            version: "1.2.3",
        };
        let got = message(&topics(), &device, &advertised(&seen));
        assert_eq!(got, golden(include_str!("fixtures/discovery-snowgauge.json")));
    }
}
```

- [ ] **Step 3: Run the tests to see them fail**

Run: `cargo test -p mw-output mqtt::discovery`
Expected: compile errors.

- [ ] **Step 4: Implement**

Insert above the tests:

```rust
use serde_json::{json, Map, Value};

use super::fields::Field;
use super::settings::Topics;

const SUPPORT_URL: &str = "https://github.com/chrissnell/modernweather";

/// What Home Assistant shows about the station itself.
#[derive(Debug, Clone, Copy)]
pub struct Device<'a> {
    /// `config.stations.id`.
    pub id: i64,
    /// The station's name.
    pub name: &'a str,
    /// The station type, e.g. `davis`.
    pub model: &'a str,
    /// The station's public web page, if a website shows it.
    pub page: Option<&'a str>,
    /// ModernWeather's version.
    pub version: &'a str,
}

/// The discovery message for one station.
pub fn message(topics: &Topics, device: &Device<'_>, fields: &[Field]) -> Value {
    let node = format!("modernweather_{}", device.id);
    let mut components = Map::new();
    for field in fields {
        let id = format!("{node}_{}", field.name);
        let mut c = json!({
            "platform": "sensor",
            "unique_id": id,
            "name": field.label,
            "suggested_display_precision": field.precision,
            "value_template": format!("{{{{ value_json.{} }}}}", field.name),
        });
        if let Some(unit) = field.unit {
            c["unit_of_measurement"] = json!(unit);
        }
        if let Some(class) = field.device_class {
            c["device_class"] = json!(class);
        }
        if let Some(class) = field.state_class {
            c["state_class"] = json!(class);
        }
        if !field.enabled {
            c["enabled_by_default"] = json!(false);
        }
        components.insert(id, c);
    }
    let mut dev = json!({
        "identifiers": [node],
        "name": device.name,
        "manufacturer": "ModernWeather",
        "model": device.model,
        "sw_version": device.version,
    });
    if let Some(page) = device.page {
        dev["configuration_url"] = json!(page);
    }
    json!({
        "device": dev,
        "origin": {
            "name": "ModernWeather",
            "sw_version": device.version,
            "support_url": SUPPORT_URL,
        },
        "state_topic": topics.state(device.id),
        "availability": [
            { "topic": topics.status() },
            { "topic": topics.availability(device.id) },
        ],
        "availability_mode": "all",
        "qos": 1,
        "components": components,
    })
}
```

- [ ] **Step 5: Run the tests to see them pass**

Run: `cargo test -p mw-output mqtt::discovery`
Expected: 2 passed. If one fails, print `serde_json::to_string_pretty(&got)` in the assertion message and compare. Fix the code if it disagrees with the spec, and the fixture only if the fixture has a typo.

- [ ] **Step 6: Commit**

```bash
git add crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/discovery.rs crates/mw-output/src/mqtt/fixtures
git commit -m "feat(mqtt): device discovery message with golden fixtures"
```

---

### Task 8: Client options, errors and the status light (`client.rs`, `status.rs`)

**Files:**
- Create: `crates/mw-output/src/mqtt/client.rs`
- Create: `crates/mw-output/src/mqtt/status.rs`
- Modify: `crates/mw-output/src/mqtt.rs`
- Modify: `crates/mw-output/src/https.rs:887` (`fn tls_config` → `pub(crate) fn tls_config`)

- [ ] **Step 1: Write the failing tests**

Add `pub mod client;`, `pub mod status;`, `pub use client::{options as client_options, Trouble};` and `pub use status::{Light, Status, StatusView};` to `mqtt.rs`.

`crates/mw-output/src/mqtt/client.rs`:

```rust
//! The `rumqttc` side: connection options, what a failure means to the owner, and how long
//! to wait before trying again.

#[cfg(test)]
mod tests {
    use super::*;
    use rumqttc::ConnectReturnCode;

    #[test]
    fn refusals() {
        let bad = ConnectionError::ConnectionRefused(ConnectReturnCode::BadUserNamePassword);
        assert_eq!(classify(&bad, false), Trouble::Rejected);
        let denied = ConnectionError::ConnectionRefused(ConnectReturnCode::NotAuthorized);
        assert_eq!(classify(&denied, false), Trouble::NotAuthorised);
        let other = ConnectionError::ConnectionRefused(ConnectReturnCode::ServiceUnavailable);
        assert_eq!(classify(&other, false), Trouble::Refused);
    }

    #[test]
    fn network_failures() {
        let refused = ConnectionError::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
        assert_eq!(classify(&refused, false), Trouble::Unreachable);
        assert_eq!(classify(&ConnectionError::NetworkTimeout, false), Trouble::Unreachable);
        let eof = ConnectionError::Io(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        assert_eq!(classify(&eof, true), Trouble::Tls, "a plain broker hangs up on a TLS hello");
        assert_eq!(classify(&eof, false), Trouble::Unreachable);
    }

    #[test]
    fn retry_delays() {
        let waits: Vec<u64> = (0..8).map(|n| retry_delay(Trouble::Unreachable, n).as_secs()).collect();
        assert_eq!(waits, vec![1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(retry_delay(Trouble::Rejected, 0), Duration::from_secs(300));
        assert_eq!(retry_delay(Trouble::NotAuthorised, 9), Duration::from_secs(300));
    }

    #[test]
    fn sentences_name_the_host() {
        assert_eq!(Trouble::Unreachable.status_sentence("ha.local"), "Can't reach ha.local, retrying.");
        assert_eq!(Trouble::Rejected.status_sentence("ha.local"), "Broker rejected the username or password.");
        assert_eq!(Trouble::Rejected.sentence("ha.local"), "Wrong username or password.");
    }
}
```

`crates/mw-output/src/mqtt/status.rs`:

```rust
//! The traffic light on the management page.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mqtt::Trouble;
    use chrono::TimeZone;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).single().expect("valid")
    }

    #[test]
    fn off_until_started() {
        assert_eq!(Status::default().view(t0()).light, Light::Off);
    }

    #[test]
    fn green_when_connected_and_sending() {
        let s = Status::default();
        s.starting("ha.local");
        s.connected();
        s.sent(t0());
        let v = s.view(t0() + chrono::Duration::seconds(12));
        assert_eq!(v.light, Light::Green);
        assert_eq!(v.sentence, "Connected, last sent 12 s ago.");
    }

    #[test]
    fn amber_while_retrying_then_red_after_ten_minutes() {
        let s = Status::default();
        s.starting("ha.local");
        s.lost(Trouble::Unreachable, t0());
        assert_eq!(s.view(t0()).light, Light::Amber);
        assert_eq!(s.view(t0()).sentence, "Can't reach ha.local, retrying.");
        s.lost(Trouble::Unreachable, t0() + chrono::Duration::minutes(5));
        assert_eq!(s.view(t0() + chrono::Duration::minutes(9)).light, Light::Amber);
        assert_eq!(s.view(t0() + chrono::Duration::minutes(10)).light, Light::Red);
    }

    #[test]
    fn red_at_once_for_credentials_and_cleared_by_a_connection() {
        let s = Status::default();
        s.starting("ha.local");
        s.lost(Trouble::NotAuthorised, t0());
        let v = s.view(t0());
        assert_eq!(v.light, Light::Red);
        assert_eq!(v.sentence, "Broker rejected the username or password.");
        s.connected();
        assert_eq!(s.view(t0()).light, Light::Green);
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p mw-output mqtt::client mqtt::status`
Expected: compile errors.

- [ ] **Step 3: Implement `client.rs`**

Insert above its tests:

```rust
use std::time::Duration;

use rumqttc::{
    AsyncClient, ConnectReturnCode, ConnectionError, LastWill, MqttOptions, QoS,
    TlsConfiguration, Transport,
};
use secrecy::ExposeSecret;

use super::settings::{MqttSettings, Topics};

/// How long to wait after the broker refuses the credentials. Fixing the account in Home
/// Assistant then fixes ModernWeather within five minutes, with no change here.
pub const CREDENTIALS_RETRY: Duration = Duration::from_secs(300);
const BACKOFF_CAP: Duration = Duration::from_secs(60);
const KEEP_ALIVE: Duration = Duration::from_secs(30);

/// Why the broker could not be used, in terms the owner can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Trouble {
    /// No answer at that address and port.
    #[error("can't reach the MQTT broker")]
    Unreachable,
    /// MQTT return code 4.
    #[error("the MQTT broker rejected the username or password")]
    Rejected,
    /// MQTT return code 5. Mosquitto's answer to a wrong password, too.
    #[error("the MQTT broker refused the connection (not authorised)")]
    NotAuthorised,
    /// The TLS handshake failed.
    #[error("the secure connection to the MQTT broker failed")]
    Tls,
    /// Any other refusal.
    #[error("the MQTT broker refused the connection")]
    Refused,
}

impl Trouble {
    /// Whether retrying with the same credentials can help.
    pub fn is_credentials(self) -> bool {
        matches!(self, Trouble::Rejected | Trouble::NotAuthorised)
    }

    /// What the Test button says.
    pub fn sentence(self, host: &str) -> String {
        match self {
            Trouble::Unreachable => format!("Can't reach {host}. Check the address and port."),
            Trouble::Rejected => "Wrong username or password.".to_string(),
            Trouble::NotAuthorised => {
                "The broker refused this username and password (not authorised).".to_string()
            }
            Trouble::Tls => format!(
                "The secure connection to {host} failed. Check the port, or turn off the \
                 secure connection."
            ),
            Trouble::Refused => format!("{host} refused the connection."),
        }
    }

    /// What the status line says while the publisher retries.
    pub fn status_sentence(self, host: &str) -> String {
        match self {
            Trouble::Unreachable => format!("Can't reach {host}, retrying."),
            Trouble::Rejected | Trouble::NotAuthorised => {
                "Broker rejected the username or password.".to_string()
            }
            Trouble::Tls => format!("The secure connection to {host} failed, retrying."),
            Trouble::Refused => format!("{host} refused the connection, retrying."),
        }
    }
}

/// What a `rumqttc` failure means. `tls` is whether TLS was asked for: a plain broker
/// answers a TLS hello by hanging up, which arrives as an end-of-file.
pub fn classify(error: &ConnectionError, tls: bool) -> Trouble {
    use std::io::ErrorKind;
    match error {
        ConnectionError::ConnectionRefused(ConnectReturnCode::BadUserNamePassword) => {
            Trouble::Rejected
        }
        ConnectionError::ConnectionRefused(ConnectReturnCode::NotAuthorized) => {
            Trouble::NotAuthorised
        }
        ConnectionError::ConnectionRefused(_) => Trouble::Refused,
        ConnectionError::Tls(_) => Trouble::Tls,
        ConnectionError::Io(io)
            if tls
                && matches!(
                    io.kind(),
                    ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::InvalidData
                ) =>
        {
            Trouble::Tls
        }
        _ => Trouble::Unreachable,
    }
}

/// How long to wait before the next attempt: 1 s doubling to 60 s, or five minutes after a
/// credentials refusal.
pub fn retry_delay(trouble: Trouble, failures: u32) -> Duration {
    if trouble.is_credentials() {
        return CREDENTIALS_RETRY;
    }
    Duration::from_secs(1u64 << failures.min(6)).min(BACKOFF_CAP)
}

/// Connection options. `role` makes the client id (`<prefix>-publisher`, `-cleanup`,
/// `-test`) so the three never kick each other off the broker. `will` sets the last will:
/// `offline` on the status topic, retained, which is what makes every sensor unavailable when
/// ModernWeather stops without saying goodbye.
pub fn options(settings: &MqttSettings, role: &str, will: bool) -> MqttOptions {
    let id = format!("{}-{role}", settings.topics.prefix.replace('/', "-"));
    let mut o = MqttOptions::new(id, settings.host.clone(), settings.port);
    o.set_keep_alive(KEEP_ALIVE);
    o.set_clean_session(true);
    if let Some(user) = &settings.username {
        let password = settings
            .password
            .as_ref()
            .map(|p| p.expose_secret().to_string())
            .unwrap_or_else(String::new);
        o.set_credentials(user.clone(), password);
    }
    if will {
        o.set_last_will(LastWill::new(settings.topics.status(), "offline", QoS::AtLeastOnce, true));
    }
    if settings.tls {
        o.set_transport(Transport::tls_with_config(TlsConfiguration::Rustls(
            crate::https::tls_config(),
        )));
    }
    o
}

/// Remove one station from Home Assistant: an empty retained payload deletes the device, and
/// the state and availability topics are cleared with it. Returns how many were queued.
pub fn clear_station(client: &AsyncClient, topics: &Topics, station: i64) -> u64 {
    let mut queued = 0;
    for topic in [topics.discovery(station), topics.state(station), topics.availability(station)] {
        if client.try_publish(topic, QoS::AtLeastOnce, true, Vec::<u8>::new()).is_ok() {
            queued += 1;
        }
    }
    queued
}
```

In `crates/mw-output/src/https.rs`, change `fn tls_config() -> Arc<rustls::ClientConfig> {` to `pub(crate) fn tls_config() -> Arc<rustls::ClientConfig> {`.

- [ ] **Step 4: Implement `status.rs`**

Insert above its tests:

```rust
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};

use super::client::Trouble;

const RED_AFTER_MINUTES: i64 = 10;

/// The light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    /// The output is off.
    Off,
    /// Connected and sending.
    Green,
    /// Connecting, or retrying for under ten minutes.
    Amber,
    /// The broker refused the credentials, or amber for ten minutes.
    Red,
}

impl Light {
    /// `off`, `green`, `amber` or `red`.
    pub fn as_str(self) -> &'static str {
        match self {
            Light::Off => "off",
            Light::Green => "green",
            Light::Amber => "amber",
            Light::Red => "red",
        }
    }
}

/// What the page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusView {
    /// The light.
    pub light: Light,
    /// One sentence, shown as is.
    pub sentence: String,
    /// When the last state message went out.
    pub last_sent: Option<DateTime<Utc>>,
}

#[derive(Debug, Default)]
struct Inner {
    host: Option<String>,
    connected: bool,
    last_sent: Option<DateTime<Utc>>,
    trouble: Option<(Trouble, DateTime<Utc>)>,
}

/// The publisher writes this; the management API reads it.
#[derive(Debug, Default)]
pub struct Status {
    inner: Mutex<Inner>,
}

impl Status {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The publisher started, talking to `host`.
    pub fn starting(&self, host: &str) {
        *self.lock() = Inner { host: Some(host.to_string()), ..Inner::default() };
    }

    /// The broker accepted the connection.
    pub fn connected(&self) {
        let mut i = self.lock();
        i.connected = true;
        i.trouble = None;
    }

    /// A tick went out.
    pub fn sent(&self, at: DateTime<Utc>) {
        self.lock().last_sent = Some(at);
    }

    /// The connection failed. Trouble that continues keeps its first `since`.
    pub fn lost(&self, trouble: Trouble, at: DateTime<Utc>) {
        let mut i = self.lock();
        i.connected = false;
        let since = i.trouble.map_or(at, |(_, since)| since);
        i.trouble = Some((trouble, since));
    }

    /// The publisher stopped.
    pub fn stopped(&self) {
        *self.lock() = Inner::default();
    }

    /// The light and sentence at `now`.
    pub fn view(&self, now: DateTime<Utc>) -> StatusView {
        let i = self.lock();
        let Some(host) = i.host.as_deref() else {
            return StatusView { light: Light::Off, sentence: "Off.".to_string(), last_sent: None };
        };
        if let Some((trouble, since)) = i.trouble {
            let long = now - since >= chrono::Duration::minutes(RED_AFTER_MINUTES);
            let light = if trouble.is_credentials() || long { Light::Red } else { Light::Amber };
            return StatusView {
                light,
                sentence: trouble.status_sentence(host),
                last_sent: i.last_sent,
            };
        }
        if !i.connected {
            return StatusView {
                light: Light::Amber,
                sentence: format!("Connecting to {host}…"),
                last_sent: i.last_sent,
            };
        }
        let sentence = match i.last_sent {
            Some(at) => format!("Connected, last sent {} ago.", ago(now - at)),
            None => "Connected, nothing sent yet.".to_string(),
        };
        StatusView { light: Light::Green, sentence, last_sent: i.last_sent }
    }
}

fn ago(d: chrono::Duration) -> String {
    let s = d.num_seconds().max(0);
    if s < 120 {
        format!("{s} s")
    } else {
        format!("{} min", s / 60)
    }
}
```

- [ ] **Step 5: Run the tests to see them pass**

Run: `cargo test -p mw-output mqtt::client mqtt::status`
Expected: 8 passed.

- [ ] **Step 6: Commit**

```bash
git add crates/mw-output/src/https.rs crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/client.rs crates/mw-output/src/mqtt/status.rs
git commit -m "feat(mqtt): client options, failure sentences and the status light"
```

---

### Task 9: Self-metrics

**Files:**
- Modify: `crates/mw-output/src/metrics.rs`
- Modify: `docs/service-architecture.md` (§5.10 table)

- [ ] **Step 1: Add the series**

In `crates/mw-output/src/metrics.rs`, at the end of `pub fn register()`, add:

```rust
    metrics::describe_counter!(
        "mw_mqtt_published_total",
        "Messages the MQTT output queued for the broker, by kind: state, discovery, \
         availability, status, clear."
    );
    metrics::describe_counter!(
        "mw_mqtt_dropped_total",
        "State messages the MQTT output did not send, because the broker was not connected \
         or the send queue was full. Lossy by design: Home Assistant would date a late \
         reading by its arrival."
    );
    metrics::describe_counter!(
        "mw_mqtt_reconnects_total",
        "Times the MQTT output lost a connection it had."
    );
    metrics::describe_gauge!(
        "mw_mqtt_connected",
        "1 while the MQTT output is connected to its broker."
    );
```

At the end of the file, add:

```rust
/// What the MQTT output publishes, the closed set of `kind` labels.
pub const MQTT_KINDS: [&str; 5] = ["state", "discovery", "availability", "status", "clear"];

/// Zero every MQTT series for one component, so a dashboard sees 0 rather than nothing.
pub fn mqtt_arm(id: &ComponentId) {
    for kind in MQTT_KINDS {
        metrics::counter!("mw_mqtt_published_total", "component" => id.to_string(), "kind" => kind)
            .increment(0);
    }
    metrics::counter!("mw_mqtt_dropped_total", "component" => id.to_string()).increment(0);
    metrics::counter!("mw_mqtt_reconnects_total", "component" => id.to_string()).increment(0);
    metrics::gauge!("mw_mqtt_connected", "component" => id.to_string()).set(0.0);
}

/// One message queued. `kind` is one of [`MQTT_KINDS`].
pub fn mqtt_published(id: &ComponentId, kind: &'static str) {
    metrics::counter!("mw_mqtt_published_total", "component" => id.to_string(), "kind" => kind)
        .increment(1);
}

/// Messages not sent.
pub fn mqtt_dropped(id: &ComponentId, n: u64) {
    metrics::counter!("mw_mqtt_dropped_total", "component" => id.to_string()).increment(n);
}

/// A connection that was up went down.
pub fn mqtt_reconnect(id: &ComponentId) {
    metrics::counter!("mw_mqtt_reconnects_total", "component" => id.to_string()).increment(1);
}

/// Connected or not.
pub fn mqtt_connected(id: &ComponentId, up: bool) {
    metrics::gauge!("mw_mqtt_connected", "component" => id.to_string())
        .set(if up { 1.0 } else { 0.0 });
}
```

If `ComponentId` is not already imported in `metrics.rs`, add `use mw_component::ComponentId;`.

- [ ] **Step 2: Add rows to §5.10**

In `docs/service-architecture.md`, find the §5.10 metrics table (search for `| mw_output_attempts_total`) and add after the `mw_output_*` rows:

```markdown
| `mw_mqtt_published_total` | counter | `component`, `kind` | messages queued for the broker, by kind |
| `mw_mqtt_dropped_total` | counter | `component` | state not sent while disconnected; Lossy by design |
| `mw_mqtt_reconnects_total` | counter | `component` | a connection that was up went down |
| `mw_mqtt_connected` | gauge | `component` | 1 while connected |
```

- [ ] **Step 3: Build**

Run: `cargo build -p mw-output`
Expected: success.

- [ ] **Step 4: Commit**

```bash
git add crates/mw-output/src/metrics.rs docs/service-architecture.md
git commit -m "feat(mqtt): self-metrics"
```

---

### Task 10: Shared state and the fold component (`mqtt.rs`, `fold.rs`)

**Files:**
- Modify: `crates/mw-output/src/mqtt.rs`
- Create: `crates/mw-output/src/mqtt/fold.rs`

- [ ] **Step 1: Write the failing test**

Add `pub mod fold;` to `mqtt.rs`. Create `fold.rs`:

```rust
//! `mqtt:fold`: takes each reading into [`Shared`]. No I/O, so the Lossy subscription's
//! five-second deadline is never at risk.

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use mw_component::{Generation, ReadingBatch};
    use mw_types::{Envelope, OriginId, Provenance, Reading, Seq};

    fn cx() -> Cx {
        let (_tx, rx) = tokio::sync::watch::channel(Generation::ZERO);
        Cx::new(
            ComponentId::new("mqtt:fold").expect("valid"),
            tokio_util::sync::CancellationToken::new(),
            Generation::ZERO,
            rx,
        )
    }

    fn envelope(station: &str, temp: f32) -> Envelope {
        let now = Utc::now();
        Envelope {
            station: StationKey::new(station),
            observed_at: now,
            received_at: now,
            provenance: Provenance::admitted(OriginId::new([1; 16]), Seq::new(1)),
            reading: Arc::new(Reading { time: now, out_temp: Some(temp), ..Reading::default() }),
        }
    }

    #[tokio::test]
    async fn folds_configured_stations_and_ignores_the_rest() {
        let shared = Shared::new();
        let zones = [(StationKey::new("backyard"), None)].into_iter().collect();
        let mut fold = Fold::new(Arc::clone(&shared), zones);
        let batch = ReadingBatch::new(vec![envelope("backyard", 41.0), envelope("elsewhere", 9.0)]);
        fold.readings(batch, &cx()).await.expect("folds");
        let boards = shared.boards();
        assert!(boards.get(&StationKey::new("backyard")).is_some_and(|b| b.seen().contains("out_temp")));
        assert!(boards.get(&StationKey::new("elsewhere")).is_none());
    }
}
```

**Before running:** check how `OriginId` and `Seq` are built in `crates/mw-pipeline/src/testing.rs` (`fn node` and `fn admitted`) and use the same constructors here. `OriginId::new([1; 16])` above is a guess at the constructor's shape. `tokio-util` is already a dev-dependency of `mw-output`.

- [ ] **Step 2: Run the test to see it fail**

Run: `cargo test -p mw-output mqtt::fold`
Expected: compile errors (`Shared`, `Fold` not defined).

- [ ] **Step 3: Implement `Shared`**

Append to `crates/mw-output/src/mqtt.rs`:

```rust
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, Utc};
use mw_component::Zone;
use mw_types::{Reading, StationKey};

use self::board::StationBoard;

/// What `mqtt:fold` writes and `mqtt:publish` reads. The binary keeps one for the life of
/// the process (`boot::Slots`), so a re-plan does not lose today's figures.
#[derive(Debug, Default)]
pub struct Shared {
    boards: Mutex<BTreeMap<StationKey, StationBoard>>,
    status: Status,
}

impl Shared {
    /// A fresh one.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Take in one reading for one station.
    pub fn fold(
        &self,
        station: &StationKey,
        reading: &Arc<Reading>,
        received_at: DateTime<Utc>,
        zone: Option<Zone>,
    ) {
        self.boards()
            .entry(station.clone())
            .or_default()
            .fold(reading, received_at, zone);
    }

    /// The light and sentence for the management page.
    pub fn status(&self, now: DateTime<Utc>) -> StatusView {
        self.status.view(now)
    }

    pub(crate) fn status_mut(&self) -> &Status {
        &self.status
    }

    pub(crate) fn boards(&self) -> MutexGuard<'_, BTreeMap<StationKey, StationBoard>> {
        self.boards.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
```

(`status_mut` takes `&self` because `Status` locks internally. The name says the publisher writes through it.)

- [ ] **Step 4: Implement `Fold`**

Insert above the tests in `fold.rs`:

```rust
use std::collections::BTreeMap;
use std::sync::Arc;

use mw_component::{BoxFuture, ComponentError, Cx, OnReading, ReadingBatch, Zone};
use mw_types::StationKey;

use super::Shared;

/// The `mqtt:fold` body.
#[derive(Debug)]
pub struct Fold {
    shared: Arc<Shared>,
    zones: BTreeMap<StationKey, Option<Zone>>,
}

impl Fold {
    /// Fold the stations in `zones`, each in its own zone.
    pub fn new(shared: Arc<Shared>, zones: BTreeMap<StationKey, Option<Zone>>) -> Self {
        Self { shared, zones }
    }
}

impl OnReading for Fold {
    fn readings<'a>(
        &'a mut self,
        batch: ReadingBatch,
        _cx: &'a Cx,
    ) -> BoxFuture<'a, Result<(), ComponentError>> {
        Box::pin(async move {
            for envelope in batch.envelopes() {
                if let Some(zone) = self.zones.get(&envelope.station) {
                    self.shared.fold(&envelope.station, &envelope.reading, envelope.received_at, *zone);
                }
            }
            Ok(())
        })
    }
}
```

The test above names `ComponentId`. Add `use mw_component::ComponentId;` inside the test module if `super::*` does not bring it in.

- [ ] **Step 5: Run the test to see it pass**

Run: `cargo test -p mw-output mqtt::fold`
Expected: 1 passed.

- [ ] **Step 6: Commit**

```bash
git add crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/fold.rs
git commit -m "feat(mqtt): shared state and the mqtt:fold body"
```

---

### Task 11: The publisher (`publisher.rs`)

**Files:**
- Create: `crates/mw-output/src/mqtt/publisher.rs`
- Modify: `crates/mw-output/src/mqtt.rs`

This task has no unit test of the loop itself. The loop is I/O, and Task 16's broker tests cover it. The pure decision it makes (does a station need its discovery re-sent?) is tested here.

- [ ] **Step 1: Write the failing test**

Add `pub mod publisher;` and `pub use publisher::{MqttStation, Publisher, PublisherParts};` to `mqtt.rs`. Create `publisher.rs` with:

```rust
//! `mqtt:publish`: owns the broker connection and sends on the interval.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_is_resent_when_forced_new_or_changed() {
        let mut s = Session::default();
        assert!(needs_discovery(&s, 3, &["out_temp"], false), "never announced");
        s.announced.insert(3, vec!["out_temp"]);
        assert!(!needs_discovery(&s, 3, &["out_temp"], false));
        assert!(needs_discovery(&s, 3, &["out_temp", "rain_rate"], false), "a new measurement");
        assert!(needs_discovery(&s, 3, &["out_temp"], true), "Home Assistant restarted");
    }
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p mw-output mqtt::publisher`
Expected: compile errors.

- [ ] **Step 3: Implement**

Insert above the tests:

```rust
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use mw_component::{
    BoxFuture, ComponentError, ComponentId, Cx, Deferred, Extremum, LatestQuery, RawExtremeQuery,
    ReadingStore, Serve, SnowCache, SnowTotals, Store, WindowedView, Zone,
};
use mw_types::{Agg, MetricKey, StationKey, Window};
use rumqttc::{AsyncClient, Event, EventLoop, Outgoing, Packet, Publish, QoS};
use tokio::time::Instant;
use tracing::{info, warn};

use super::board::{local_date, start_of_day, Tick};
use super::client;
use super::discovery::{self, Device};
use super::fields::{self, Field};
use super::settings::MqttSettings;
use super::state::{self, Values};
use super::Shared;
use crate::metrics as m;

/// `rumqttc`'s request queue. Sends use `try_publish`, so a full queue drops rather than
/// blocks: delivery is Lossy.
const QUEUE: usize = 256;
const DAY_RAIN: (MetricKey, Window, Agg) = (MetricKey::RainIncremental, Window::Day, Agg::Sum);
const SEED_LOOKBACK_DAYS: i64 = 30;
const GOODBYE: Duration = Duration::from_secs(2);

/// One station the output sends.
#[derive(Debug, Clone)]
pub struct MqttStation {
    /// `config.stations.station_key`.
    pub key: StationKey,
    /// `config.stations.id`, which is what the topics use.
    pub id: i64,
    /// The station's name.
    pub name: String,
    /// Its type, e.g. `davis`.
    pub model: String,
    /// Its time zone; `None` is UTC.
    pub zone: Option<Zone>,
    /// Its public web page, if a website shows it.
    pub page: Option<String>,
}

/// What a publisher is built from.
pub struct PublisherParts {
    /// The component id.
    pub id: ComponentId,
    /// The settings.
    pub settings: MqttSettings,
    /// The stations to send.
    pub stations: Vec<MqttStation>,
    /// What `mqtt:fold` writes.
    pub shared: Arc<Shared>,
    /// The window rollup, for `day_rain` on stations that report increments.
    pub windows: Option<Arc<dyn WindowedView>>,
    /// ModernWeather's version.
    pub version: &'static str,
}

impl std::fmt::Debug for PublisherParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PublisherParts")
            .field("id", &self.id)
            .field("settings", &self.settings)
            .field("stations", &self.stations)
            .finish_non_exhaustive()
    }
}

/// The `mqtt:publish` body.
pub struct Publisher {
    parts: PublisherParts,
    store: Option<Deferred<Arc<dyn Store>>>,
    snow: Option<Deferred<Arc<dyn SnowCache>>>,
}

impl std::fmt::Debug for Publisher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Publisher").field("parts", &self.parts).finish_non_exhaustive()
    }
}

/// What this connection has told the broker.
#[derive(Debug, Default)]
struct Session {
    connected: bool,
    announced: BTreeMap<i64, Vec<&'static str>>,
    online: BTreeMap<i64, bool>,
}

/// Whether a station's discovery message must go out on this tick.
fn needs_discovery(session: &Session, station: i64, names: &[&'static str], force: bool) -> bool {
    force || session.announced.get(&station).map(Vec::as_slice) != Some(names)
}

/// One station's figures for one tick, taken under the lock and used after it.
struct Snapshot {
    seen: BTreeSet<&'static str>,
    tick: Tick,
    stale: bool,
}

impl Publisher {
    /// A publisher with no database: nothing is seeded and no snow totals are sent. The
    /// planner adds the database with [`Publisher::with_stores`].
    pub fn new(parts: PublisherParts) -> Self {
        Self { parts, store: None, snow: None }
    }

    pub(crate) fn with_stores(
        mut self,
        store: Deferred<Arc<dyn Store>>,
        snow: Deferred<Arc<dyn SnowCache>>,
    ) -> Self {
        self.store = Some(store);
        self.snow = Some(snow);
        self
    }

    fn id(&self) -> &ComponentId {
        &self.parts.id
    }

    fn settings(&self) -> &MqttSettings {
        &self.parts.settings
    }

    async fn run(self: Box<Self>, cx: Cx) -> Result<(), ComponentError> {
        self.seed().await;
        let settings = self.settings().clone();
        let (client, mut events) =
            AsyncClient::new(client::options(&settings, "publisher", true), QUEUE);
        let mut session = Session::default();
        let mut failures: u32 = 0;
        let mut next_tick = Instant::now() + settings.interval;
        self.parts.shared.status_mut().starting(&settings.host);
        m::mqtt_arm(self.id());
        loop {
            tokio::select! {
                () = cx.cancelled() => {
                    self.goodbye(&client, &mut events, &session).await;
                    return Ok(());
                }
                event = events.poll() => match event {
                    Ok(Event::Incoming(Packet::ConnAck(_))) => {
                        failures = 0;
                        session = Session { connected: true, ..Session::default() };
                        m::mqtt_connected(self.id(), true);
                        self.parts.shared.status_mut().connected();
                        info!(broker = %settings.host, port = settings.port,
                            "connected to the MQTT broker at {}:{}", settings.host, settings.port);
                        self.on_connect(&client, &mut session).await;
                    }
                    Ok(Event::Incoming(Packet::Publish(p))) => {
                        self.on_message(&client, &mut session, &p).await;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        let trouble = client::classify(&e, settings.tls);
                        if session.connected {
                            m::mqtt_reconnect(self.id());
                        }
                        if session.connected || failures == 0 {
                            warn!(broker = %settings.host, error = %e, "{}",
                                trouble.status_sentence(&settings.host));
                        }
                        session.connected = false;
                        m::mqtt_connected(self.id(), false);
                        self.parts.shared.status_mut().lost(trouble, Utc::now());
                        let wait = client::retry_delay(trouble, failures);
                        failures = failures.saturating_add(1);
                        tokio::select! {
                            () = cx.cancelled() => {
                                self.parts.shared.status_mut().stopped();
                                return Ok(());
                            }
                            () = tokio::time::sleep(wait) => {}
                        }
                    }
                },
                () = tokio::time::sleep_until(next_tick) => {
                    next_tick = Instant::now() + settings.interval;
                    self.tick(&client, &mut session, false).await;
                }
            }
        }
    }

    /// Subscribe, then discovery, `online` and the latest state, in that order.
    async fn on_connect(&self, client: &AsyncClient, session: &mut Session) {
        let t = &self.settings().topics;
        for topic in [t.home_assistant_status(), t.discovery_wildcard()] {
            if client.try_subscribe(topic, QoS::AtLeastOnce).is_err() {
                m::mqtt_dropped(self.id(), 1);
            }
        }
        self.tick(client, session, true).await;
    }

    async fn on_message(&self, client: &AsyncClient, session: &mut Session, p: &Publish) {
        let t = &self.settings().topics;
        if p.topic == t.home_assistant_status() {
            if p.payload.as_ref() == b"online" {
                info!("Home Assistant came online; sending the device list again");
                self.tick(client, session, true).await;
            }
            return;
        }
        let Some(station) = t.station_of_discovery(&p.topic) else {
            return;
        };
        if p.payload.is_empty() || self.parts.stations.iter().any(|s| s.id == station) {
            return;
        }
        let queued = client::clear_station(client, t, station);
        for _ in 0..queued {
            m::mqtt_published(self.id(), "clear");
        }
        info!(station, "removed station {station} from Home Assistant: it is no longer sent");
    }

    /// One tick. `force` re-sends every discovery message and `online`, which is what a new
    /// connection and a Home Assistant restart need.
    async fn tick(&self, client: &AsyncClient, session: &mut Session, force: bool) {
        let now = Utc::now();
        let t = self.settings().topics.clone();
        let mut out: Vec<(&MqttStation, Vec<Field>, Snapshot, Option<SnowTotals>, Option<f64>)> =
            Vec::new();
        for (station, snap) in self.snapshot(now) {
            let fields = fields::advertised(&snap.seen);
            if fields.is_empty() {
                continue;
            }
            let snow = if snap.seen.contains("snow_depth") {
                self.snow_totals(&station.key).await
            } else {
                None
            };
            let day_rain = self.day_rain(&station.key);
            out.push((station, fields, snap, snow, day_rain));
        }
        if !session.connected {
            m::mqtt_dropped(self.id(), u64::try_from(out.len()).unwrap_or(u64::MAX));
            return;
        }
        for (station, fields, ..) in &out {
            let names: Vec<&'static str> = fields.iter().map(|f| f.name).collect();
            if needs_discovery(session, station.id, &names, force) {
                let device = Device {
                    id: station.id,
                    name: &station.name,
                    model: &station.model,
                    page: station.page.as_deref(),
                    version: self.parts.version,
                };
                let payload = discovery::message(&t, &device, fields).to_string();
                self.send(client, t.discovery(station.id), payload, "discovery");
                session.announced.insert(station.id, names);
            }
        }
        if force {
            self.send(client, t.status(), "online", "status");
        }
        for (station, fields, snap, snow, day_rain) in &out {
            let values = Values { tick: &snap.tick, day_rain_window: *day_rain, snow: snow.as_ref() };
            self.send(client, t.state(station.id), state::message(fields, &values).to_string(), "state");
            let online = !snap.stale;
            if force || session.online.get(&station.id) != Some(&online) {
                let word = if online { "online" } else { "offline" };
                self.send(client, t.availability(station.id), word, "availability");
                session.online.insert(station.id, online);
            }
        }
        self.parts.shared.status_mut().sent(now);
    }

    fn snapshot(&self, now: DateTime<Utc>) -> Vec<(&MqttStation, Snapshot)> {
        let stale_after = self.settings().stale_after;
        let mut boards = self.parts.shared.boards();
        self.parts
            .stations
            .iter()
            .filter_map(|s| {
                let board = boards.get_mut(&s.key)?;
                Some((
                    s,
                    Snapshot {
                        seen: board.seen().clone(),
                        tick: board.take_tick(now, s.zone),
                        stale: board.is_stale(now, stale_after),
                    },
                ))
            })
            .collect()
    }

    fn send(&self, client: &AsyncClient, topic: String, payload: impl Into<Vec<u8>>, kind: &'static str) {
        match client.try_publish(topic, QoS::AtLeastOnce, true, payload) {
            Ok(()) => m::mqtt_published(self.id(), kind),
            Err(_) => m::mqtt_dropped(self.id(), 1),
        }
    }

    fn day_rain(&self, key: &StationKey) -> Option<f64> {
        let windows = self.parts.windows.as_ref()?;
        windows.resolve(key, &[DAY_RAIN]).ok()?.value(DAY_RAIN).ok()?
    }

    async fn snow_totals(&self, key: &StationKey) -> Option<SnowTotals> {
        let cache = self.snow.as_ref()?.load()?;
        match cache.totals(key).await {
            Ok(totals) => totals,
            Err(e) => {
                warn!(station = %key, error = %e, "could not read the snow totals for Home Assistant");
                None
            }
        }
    }

    /// Start each station from the database: its latest reading, and today's high, low and
    /// peak gust. Best effort: a failure is logged and the figures build up from live
    /// readings instead.
    async fn seed(&self) {
        let Some(store) = self.store.as_ref().and_then(Deferred::load) else {
            return;
        };
        let now = Utc::now();
        for station in &self.parts.stations {
            let latest = store
                .latest(LatestQuery {
                    station: station.key.clone(),
                    since: now - chrono::Duration::days(SEED_LOOKBACK_DAYS),
                })
                .await;
            let midnight = start_of_day(station.zone, now);
            let high = extreme(&*store, &station.key, MetricKey::OutTemp, midnight, now, Extremum::Greatest).await;
            let low = extreme(&*store, &station.key, MetricKey::OutTemp, midnight, now, Extremum::Least).await;
            let gust = extreme(&*store, &station.key, MetricKey::WindSpeed, midnight, now, Extremum::Greatest).await;
            {
                let mut boards = self.parts.shared.boards();
                let board = boards.entry(station.key.clone()).or_default();
                match latest {
                    Ok(Some(reading)) => board.seed_latest(reading),
                    Ok(None) => {}
                    Err(e) => warn!(station = %station.key, error = %e,
                        "could not read the latest stored reading for Home Assistant"),
                }
                board.seed_today(local_date(station.zone, now), high, low, gust);
            }
        }
    }

    /// Say goodbye: `offline` on the status topic, then a clean disconnect.
    async fn goodbye(&self, client: &AsyncClient, events: &mut EventLoop, session: &Session) {
        if session.connected {
            self.send(client, self.settings().topics.status(), "offline", "status");
            if client.try_disconnect().is_ok() {
                let _ = tokio::time::timeout(GOODBYE, async {
                    loop {
                        match events.poll().await {
                            Ok(Event::Outgoing(Outgoing::Disconnect)) | Err(_) => break,
                            Ok(_) => {}
                        }
                    }
                })
                .await;
            }
        }
        m::mqtt_connected(self.id(), false);
        self.parts.shared.status_mut().stopped();
    }
}

async fn extreme(
    store: &dyn Store,
    station: &StationKey,
    metric: MetricKey,
    since: DateTime<Utc>,
    until: DateTime<Utc>,
    direction: Extremum,
) -> Option<f64> {
    let query = RawExtremeQuery { station: station.clone(), metric, since, until, direction, positive_only: false };
    match store.raw_extreme(query).await {
        Ok(found) => found.map(|e| e.value),
        Err(e) => {
            warn!(%station, error = %e, "could not read today's figures from the database for Home Assistant");
            None
        }
    }
}

impl Serve for Publisher {
    fn serve(self: Box<Self>, cx: Cx) -> BoxFuture<'static, Result<(), ComponentError>> {
        Box::pin(self.run(cx))
    }
}
```

Notes for the implementer:
- `ReadingStore` is imported for its methods (`latest`, `raw_extreme`). If the compiler reports it unused because `Store`'s supertrait methods resolve anyway, delete it from the `use`.
- If `RawExtremeQuery` has fields besides those listed (`crates/mw-component/src/store.rs:810`), set them to the same defaults `mw-api-legacy` uses.
- `rumqttc`'s `EventLoop::poll` is documented as cancel-safe, which is what makes using it in `tokio::select!` correct.

- [ ] **Step 4: Run the test and the crate's clippy**

Run: `cargo test -p mw-output mqtt::publisher`
Expected: 1 passed.

Run: `PATH=~/.rustup/toolchains/1.96.0-aarch64-apple-darwin/bin:$PATH cargo clippy -p mw-output --all-targets -- -D warnings`
Expected: no warnings. Fix any it reports. Long lines are `cargo fmt`'s job: run `cargo fmt -p mw-output`.

- [ ] **Step 5: Commit**

```bash
git add crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/publisher.rs
git commit -m "feat(mqtt): the mqtt:publish service"
```

---

### Task 12: Removal and the probes (`retire.rs`, `probe.rs`)

**Files:**
- Create: `crates/mw-output/src/mqtt/retire.rs`
- Create: `crates/mw-output/src/mqtt/probe.rs`
- Modify: `crates/mw-output/src/mqtt.rs`

- [ ] **Step 1: Write the failing test**

Add `pub mod retire;`, `pub mod probe;`, `pub use retire::Retire;` and `pub use probe::{find_home_assistant, test_connection};` to `mqtt.rs`. Create `probe.rs`:

```rust
//! The management page's two buttons: Test, and Find Home Assistant.

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn the_lowest_address_is_chosen_so_the_answer_is_stable() {
        let addrs: HashSet<Ipv4Addr> =
            [Ipv4Addr::new(192, 168, 1, 40), Ipv4Addr::new(10, 0, 0, 5)].into_iter().collect();
        assert_eq!(pick(&addrs), Some("10.0.0.5".to_string()));
        assert_eq!(pick(&HashSet::new()), None);
    }
}
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p mw-output mqtt::probe`
Expected: compile errors.

- [ ] **Step 3: Implement `probe.rs`**

Insert above the tests:

```rust
use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::time::Duration;

use rumqttc::{AsyncClient, Event, Packet};
use tracing::debug;

use super::client::{self, Trouble};
use super::settings::MqttSettings;

const HOME_ASSISTANT: &str = "_home-assistant._tcp.local.";
const TEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Connect with these settings and disconnect again. Nothing is published.
pub async fn test_connection(settings: &MqttSettings) -> Result<(), Trouble> {
    let (client, mut events) = AsyncClient::new(client::options(settings, "test", false), 4);
    let outcome = tokio::time::timeout(TEST_TIMEOUT, async {
        loop {
            match events.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => return Ok(()),
                Ok(_) => {}
                Err(e) => return Err(client::classify(&e, settings.tls)),
            }
        }
    })
    .await
    .unwrap_or(Err(Trouble::Unreachable));
    let _ = client.try_disconnect();
    outcome
}

/// Browse mDNS for Home Assistant for up to `wait`, and return its IPv4 address. `None` is
/// common in Docker or Kubernetes without host networking.
pub async fn find_home_assistant(wait: Duration) -> Option<String> {
    let daemon = match mdns_sd::ServiceDaemon::new() {
        Ok(d) => d,
        Err(e) => {
            debug!(error = %e, "mDNS is not available here");
            return None;
        }
    };
    let found = match daemon.browse(HOME_ASSISTANT) {
        Ok(events) => tokio::time::timeout(wait, async {
            while let Ok(event) = events.recv_async().await {
                if let mdns_sd::ServiceEvent::ServiceResolved(service) = event {
                    if let Some(addr) = pick(&service.get_addresses_v4()) {
                        return Some(addr);
                    }
                }
            }
            None
        })
        .await
        .ok()
        .flatten(),
        Err(e) => {
            debug!(error = %e, "could not browse mDNS for Home Assistant");
            None
        }
    };
    let _ = daemon.shutdown();
    found
}

fn pick(addrs: &HashSet<Ipv4Addr>) -> Option<String> {
    addrs.iter().min().map(ToString::to_string)
}
```

- [ ] **Step 4: Implement `retire.rs`**

```rust
//! `mqtt:retire`: while the output is off, remove ModernWeather's devices from Home
//! Assistant. Runs once per plan.

use std::collections::BTreeSet;
use std::time::Duration;

use mw_component::{BoxFuture, ComponentError, ComponentId, Cx, Tick};
use rumqttc::{AsyncClient, Event, Outgoing, Packet, QoS};
use tokio::time::Instant;
use tracing::info;

use super::client::{self, Trouble};
use super::settings::MqttSettings;
use crate::metrics as m;

/// How long to collect retained discovery messages after subscribing.
const SWEEP: Duration = Duration::from_secs(3);
const GOODBYE: Duration = Duration::from_secs(2);

/// The `mqtt:retire` body.
#[derive(Debug)]
pub struct Retire {
    id: ComponentId,
    settings: MqttSettings,
}

impl Retire {
    /// Remove the devices these settings would have published.
    pub fn new(id: ComponentId, settings: MqttSettings) -> Self {
        Self { id, settings }
    }

    async fn run(&self, cx: &Cx) -> Result<(), ComponentError> {
        let t = &self.settings.topics;
        let (client, mut events) =
            AsyncClient::new(client::options(&self.settings, "cleanup", false), 64);
        let mut found = BTreeSet::new();
        let mut sweep_ends: Option<Instant> = None;
        loop {
            let wait = sweep_ends.map_or(SWEEP, |end| end.saturating_duration_since(Instant::now()));
            tokio::select! {
                () = cx.cancelled() => return Err(ComponentError::Cancelled),
                () = tokio::time::sleep(wait), if sweep_ends.is_some() => break,
                event = events.poll() => match event {
                    Ok(Event::Incoming(Packet::ConnAck(_))) => {
                        client
                            .try_subscribe(t.discovery_wildcard(), QoS::AtLeastOnce)
                            .map_err(|_| ComponentError::tick(
                                "subscribe to Home Assistant's device list", Trouble::Unreachable))?;
                    }
                    Ok(Event::Incoming(Packet::SubAck(_))) => sweep_ends = Some(Instant::now() + SWEEP),
                    Ok(Event::Incoming(Packet::Publish(p))) if !p.payload.is_empty() => {
                        if let Some(station) = t.station_of_discovery(&p.topic) {
                            found.insert(station);
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        return Err(ComponentError::tick(
                            format!("connect to the MQTT broker at {}", self.settings.host),
                            client::classify(&e, self.settings.tls),
                        ));
                    }
                },
            }
        }
        for station in &found {
            for _ in 0..client::clear_station(&client, t, *station) {
                m::mqtt_published(&self.id, "clear");
            }
        }
        if client.try_publish(t.status(), QoS::AtLeastOnce, true, Vec::<u8>::new()).is_ok() {
            m::mqtt_published(&self.id, "clear");
        }
        if client.try_disconnect().is_ok() {
            let _ = tokio::time::timeout(GOODBYE, async {
                loop {
                    match events.poll().await {
                        Ok(Event::Outgoing(Outgoing::Disconnect)) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            })
            .await;
        }
        info!(stations = found.len(),
            "the MQTT output is off: removed {} station(s) from Home Assistant", found.len());
        Ok(())
    }
}

impl Tick for Retire {
    fn tick<'a>(&'a mut self, cx: &'a Cx) -> BoxFuture<'a, Result<(), ComponentError>> {
        Box::pin(self.run(cx))
    }
}
```

- [ ] **Step 5: Run the test and clippy**

Run: `cargo test -p mw-output mqtt::probe && PATH=~/.rustup/toolchains/1.96.0-aarch64-apple-darwin/bin:$PATH cargo clippy -p mw-output --all-targets -- -D warnings`
Expected: 1 passed, no warnings.

- [ ] **Step 6: Commit**

```bash
git add crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/retire.rs crates/mw-output/src/mqtt/probe.rs
git commit -m "feat(mqtt): remove devices when off; test connection and find Home Assistant"
```

---

### Task 13: The planner (`plan.rs`)

**Files:**
- Create: `crates/mw-output/src/mqtt/plan.rs`
- Modify: `crates/mw-output/src/mqtt.rs`

- [ ] **Step 1: Write the failing tests**

Add `pub mod plan;` and `pub use plan::{register, MqttConfig, MqttOutput, MqttPlanError, FOLD_ID, PUBLISH_ID, RETIRE_ID};` to `mqtt.rs`. Create `plan.rs`:

```rust
//! Declares the MQTT components from the configuration.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mqtt::RawSettings;

    struct Fake {
        output: Option<MqttOutput>,
        shared: Option<Arc<Shared>>,
        stream: bool,
    }

    impl MqttConfig for Fake {
        fn mqtt_output(&self) -> Option<MqttOutput> {
            self.output.clone()
        }
        fn mqtt_stations(&self) -> Vec<MqttStation> {
            vec![MqttStation {
                key: StationKey::new("backyard"),
                id: 3,
                name: "Backyard".into(),
                model: "davis".into(),
                zone: None,
                page: None,
            }]
        }
        fn mqtt_shared(&self) -> Option<&Arc<Shared>> {
            self.shared.as_ref()
        }
        fn mqtt_windows(&self) -> Option<&Arc<dyn WindowedView>> {
            None
        }
        fn has_reading_stream(&self) -> bool {
            self.stream
        }
        fn software_version(&self) -> &'static str {
            "test"
        }
    }

    fn output(enabled: bool) -> Option<MqttOutput> {
        Some(MqttOutput {
            enabled,
            settings: MqttSettings::from_raw(RawSettings { host: "ha.local".into(), ..RawSettings::default() }),
        })
    }

    fn ids(cfg: &Fake) -> Vec<String> {
        let mut out = Vec::new();
        register(cfg, &mut out).expect("plans");
        out.iter().map(|s| s.id.to_string()).collect()
    }

    #[test]
    fn nothing_without_a_row() {
        assert!(ids(&Fake { output: None, shared: Some(Shared::new()), stream: true }).is_empty());
    }

    #[test]
    fn on_plans_fold_and_publish() {
        let cfg = Fake { output: output(true), shared: Some(Shared::new()), stream: true };
        assert_eq!(ids(&cfg), vec![FOLD_ID.to_string(), PUBLISH_ID.to_string()]);
        let mut out = Vec::new();
        register(&cfg, &mut out).expect("plans");
        assert!(matches!(
            out[0].trigger,
            Trigger::OnReading { filter: ReadingFilter::All, policy: ReadingPolicy::Lossy, .. }
        ));
        assert!(matches!(out[1].trigger, Trigger::Service));
    }

    #[test]
    fn off_plans_the_cleanup() {
        let cfg = Fake { output: output(false), shared: Some(Shared::new()), stream: true };
        assert_eq!(ids(&cfg), vec![RETIRE_ID.to_string()]);
    }

    #[test]
    fn no_reading_pipeline_plans_nothing() {
        assert!(ids(&Fake { output: output(true), shared: Some(Shared::new()), stream: false }).is_empty());
    }

    #[test]
    fn a_changed_password_changes_the_publishers_digest() {
        let digest = |password: &str| {
            let mut o = output(true).expect("some");
            o.settings.username = Some("mw".into());
            o.settings.password = Some(secrecy::SecretString::from(password.to_string()));
            let cfg = Fake { output: Some(o), shared: Some(Shared::new()), stream: true };
            let mut out = Vec::new();
            register(&cfg, &mut out).expect("plans");
            out[1].config_digest
        };
        assert_ne!(digest("a"), digest("b"));
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p mw-output mqtt::plan`
Expected: compile errors.

- [ ] **Step 3: Implement**

Insert above the tests:

```rust
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use mw_component::{
    Builder, Capability, ComponentId, ComponentIdError, ComponentSpec, ConfigDigest, Need,
    ReadingFilter, ReadingPolicy, SnowCache, Store, Trigger, WindowedView, Zone,
};
use mw_types::StationKey;
use secrecy::ExposeSecret;
use tracing::warn;

use super::fold::Fold;
use super::publisher::{MqttStation, Publisher, PublisherParts};
use super::retire::Retire;
use super::settings::MqttSettings;
use super::Shared;

/// The fold component's id.
pub const FOLD_ID: &str = "mqtt:fold";
/// The publisher's id.
pub const PUBLISH_ID: &str = "mqtt:publish";
/// The cleanup component's id.
pub const RETIRE_ID: &str = "mqtt:retire";

const FOLD_DEADLINE: Duration = Duration::from_secs(5);
const RETIRE_DEADLINE: Duration = Duration::from_secs(30);

/// The `mqtt_output` row.
#[derive(Debug, Clone)]
pub struct MqttOutput {
    /// The page's switch.
    pub enabled: bool,
    /// The settings, defaults applied.
    pub settings: MqttSettings,
}

/// What the planner needs from the configuration. The binary implements it (§1.3 rule 1).
pub trait MqttConfig {
    /// The `mqtt_output` row, or `None` if the output was never set up.
    fn mqtt_output(&self) -> Option<MqttOutput>;
    /// The stations to send: every station, or the chosen ones.
    fn mqtt_stations(&self) -> Vec<MqttStation>;
    /// The state shared by `mqtt:fold` and `mqtt:publish`, kept across re-plans.
    fn mqtt_shared(&self) -> Option<&Arc<Shared>>;
    /// The window rollup, if this node has one.
    fn mqtt_windows(&self) -> Option<&Arc<dyn WindowedView>>;
    /// Whether this node has a reading pipeline to subscribe to.
    fn has_reading_stream(&self) -> bool;
    /// ModernWeather's version, for the device's `sw_version`.
    fn software_version(&self) -> &'static str;
}

/// Why the MQTT components could not be planned.
#[derive(Debug, thiserror::Error)]
pub enum MqttPlanError {
    /// A component id did not parse; a bug in this file.
    #[error(transparent)]
    Id(#[from] ComponentIdError),
    /// The binary did not attach [`Shared`].
    #[error("the MQTT output has no shared state to publish from (a wiring mistake in the binary)")]
    NoSharedState,
}

/// Declare the MQTT components.
pub fn register<C: MqttConfig + ?Sized>(
    cfg: &C,
    out: &mut Vec<ComponentSpec>,
) -> Result<(), MqttPlanError> {
    let Some(output) = cfg.mqtt_output() else {
        return Ok(());
    };
    if !output.enabled {
        out.push(retire_spec(output.settings)?);
        return Ok(());
    }
    let shared = cfg.mqtt_shared().cloned().ok_or(MqttPlanError::NoSharedState)?;
    if !cfg.has_reading_stream() {
        warn!(
            "the MQTT output is on, but this node has no reading pipeline, so there is \
             nothing to send to Home Assistant"
        );
        return Ok(());
    }
    let stations = cfg.mqtt_stations();
    out.push(fold_spec(&stations, &shared)?);
    out.push(publish_spec(
        output.settings,
        stations,
        shared,
        cfg.mqtt_windows().cloned(),
        cfg.software_version(),
    )?);
    Ok(())
}

/// Everything that should restart the publisher when it changes, password included.
fn settings_digest(s: &MqttSettings) -> impl std::hash::Hash {
    (
        s.host.clone(),
        s.port,
        s.tls,
        s.username.clone(),
        s.password.as_ref().map(|p| p.expose_secret().to_string()),
        s.interval.as_secs(),
        s.stale_after.as_secs(),
        s.topics.clone(),
    )
}

fn stations_digest(stations: &[MqttStation]) -> Vec<(String, i64, String, String, Option<&'static str>, Option<String>)> {
    stations
        .iter()
        .map(|s| {
            (s.key.to_string(), s.id, s.name.clone(), s.model.clone(), s.zone.map(Zone::name), s.page.clone())
        })
        .collect()
}

fn fold_spec(stations: &[MqttStation], shared: &Arc<Shared>) -> Result<ComponentSpec, MqttPlanError> {
    let id = ComponentId::new(FOLD_ID)?;
    let zones: BTreeMap<StationKey, Option<Zone>> =
        stations.iter().map(|s| (s.key.clone(), s.zone)).collect();
    let digest = ConfigDigest::of(&stations_digest(stations));
    let shared = Arc::clone(shared);
    Ok(ComponentSpec::new(
        id,
        Trigger::OnReading {
            filter: ReadingFilter::All,
            policy: ReadingPolicy::Lossy,
            deadline: FOLD_DEADLINE,
        },
        Builder::on_reading(move |_cx| {
            let fold = Fold::new(Arc::clone(&shared), zones.clone());
            async move { Ok(fold) }
        }),
    )
    .config_digest(digest))
}

fn publish_spec(
    settings: MqttSettings,
    stations: Vec<MqttStation>,
    shared: Arc<Shared>,
    windows: Option<Arc<dyn WindowedView>>,
    version: &'static str,
) -> Result<ComponentSpec, MqttPlanError> {
    let id = ComponentId::new(PUBLISH_ID)?;
    let digest = ConfigDigest::of(&(settings_digest(&settings), stations_digest(&stations), version));
    let spec_id = id.clone();
    Ok(ComponentSpec::new(
        spec_id,
        Trigger::Service,
        Builder::serve(move |cx| {
            let parts = PublisherParts {
                id: id.clone(),
                settings: settings.clone(),
                stations: stations.clone(),
                shared: Arc::clone(&shared),
                windows: windows.clone(),
                version,
            };
            async move {
                let store = cx.deferred::<Arc<dyn Store>>()?;
                let snow = cx.deferred::<Arc<dyn SnowCache>>()?;
                Ok(Publisher::new(parts).with_stores(store, snow))
            }
        }),
    )
    .requires([Need::soft(Capability::ReadingStore), Need::soft(Capability::SnowCache)])
    .config_digest(digest))
}

fn retire_spec(settings: MqttSettings) -> Result<ComponentSpec, MqttPlanError> {
    let id = ComponentId::new(RETIRE_ID)?;
    let digest = ConfigDigest::of(&settings_digest(&settings));
    let body_id = id.clone();
    Ok(ComponentSpec::new(
        id,
        Trigger::OnStartup { deadline: RETIRE_DEADLINE },
        Builder::tick(move |_cx| {
            let retire = Retire::new(body_id.clone(), settings.clone());
            async move { Ok(retire) }
        }),
    )
    .config_digest(digest))
}
```

If `ConfigDigest::of(&impl Hash)` will not take the `impl Hash` return type through a reference in a tuple, change `settings_digest` to return the concrete tuple type.

- [ ] **Step 4: Run the tests and clippy**

Run: `cargo test -p mw-output mqtt:: && PATH=~/.rustup/toolchains/1.96.0-aarch64-apple-darwin/bin:$PATH cargo clippy -p mw-output --all-targets -- -D warnings`
Expected: every `mqtt::` test passes, no warnings. (`clippy::type_complexity` may object to `stations_digest`'s return type. If it does, give the tuple a `type StationDigest = …;` alias.)

- [ ] **Step 5: Commit**

```bash
git add crates/mw-output/src/mqtt.rs crates/mw-output/src/mqtt/plan.rs
git commit -m "feat(mqtt): plan mqtt:fold, mqtt:publish and mqtt:retire"
```

---

### Task 14: Configuration storage (`mw-store`)

**Files:**
- Create: `migrations/config/20261206120000_mqtt_output.sql`
- Modify: `crates/mw-store/src/config_db.rs`
- Modify: `crates/mw-store/src/config_admin.rs`
- Modify: `crates/mw-store/src/lib.rs:57-60` (re-export)

- [ ] **Step 1: Write the migration**

`migrations/config/20261206120000_mqtt_output.sql`:

```sql
-- The MQTT output to Home Assistant
-- (docs/superpowers/specs/2026-12-05-mqtt-home-assistant-design.md).
--
-- One row, because a node publishes to one broker: `id = 1`, as `aeris_account` does.
-- `password` is plain TEXT here and a `SecretString` from the moment Rust reads it (D-33);
-- no endpoint returns it. NULL in the optional columns means "the default", which lives in
-- `mw_output::mqtt::settings`, so a default can change without a migration.
--
-- `mqtt_station` lists the chosen stations when `all_stations = 0`, and is ignored when it is
-- 1. A separate table rather than new `station_service` rows, because that table's
-- `service` CHECK would need a rebuild to admit `mqtt`.
CREATE TABLE mqtt_output (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    enabled             INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    host                TEXT NOT NULL CHECK (length(trim(host)) > 0),
    port                INTEGER CHECK (port IS NULL OR (port > 0 AND port < 65536)),
    tls                 INTEGER NOT NULL DEFAULT 0 CHECK (tls IN (0, 1)),
    username            TEXT,
    password            TEXT,
    interval_seconds    INTEGER CHECK (interval_seconds IS NULL OR interval_seconds >= 5),
    stale_after_seconds INTEGER CHECK (stale_after_seconds IS NULL OR stale_after_seconds > 0),
    all_stations        INTEGER NOT NULL DEFAULT 1 CHECK (all_stations IN (0, 1)),
    topic_prefix        TEXT,
    discovery_prefix    TEXT,
    created_at          INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at          INTEGER NOT NULL DEFAULT (unixepoch()),
    CHECK (password IS NULL OR username IS NOT NULL)
) STRICT;

CREATE TABLE mqtt_station (
    station_key TEXT PRIMARY KEY REFERENCES stations (station_key) ON DELETE CASCADE
) STRICT;
```

- [ ] **Step 2: Add the tables to the migration test**

In `crates/mw-store/src/config_db.rs`, in `migrations_apply_from_empty` (around line 337), add `"mqtt_output"` and `"mqtt_station"` to the list of required tables.

- [ ] **Step 3: Write the failing tests**

At the end of the `#[cfg(test)] mod tests` in `crates/mw-store/src/config_admin.rs`, add:

```rust
    async fn mqtt_memory() -> sqlx::SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("an in-memory database");
        crate::config_db::MIGRATOR.run(&pool).await.expect("migrates");
        pool
    }

    fn mqtt_write(password: Option<&str>) -> MqttWrite {
        MqttWrite {
            enabled: true,
            host: "homeassistant.local".into(),
            port: None,
            tls: false,
            username: Some("modernweather".into()),
            password: password.map(str::to_string),
            interval_seconds: Some(30),
            stale_after_seconds: None,
            all_stations: true,
            stations: Vec::new(),
            topic_prefix: None,
            discovery_prefix: None,
        }
    }

    #[tokio::test]
    async fn mqtt_password_is_kept_when_not_retyped() {
        let pool = mqtt_memory().await;
        let mut conn = pool.acquire().await.expect("a connection");
        apply(&mut conn, &Change::PutMqtt(mqtt_write(Some("s3cret")))).await.expect("saves");
        apply(&mut conn, &Change::PutMqtt(mqtt_write(None))).await.expect("saves again");
        let row = crate::config_db::mqtt_output(&mut conn).await.expect("reads").expect("a row");
        assert_eq!(row.password.map(|p| secrecy::ExposeSecret::expose_secret(&p).to_string()),
            Some("s3cret".to_string()));
    }

    #[tokio::test]
    async fn mqtt_clearing_the_username_clears_the_password() {
        let pool = mqtt_memory().await;
        let mut conn = pool.acquire().await.expect("a connection");
        apply(&mut conn, &Change::PutMqtt(mqtt_write(Some("s3cret")))).await.expect("saves");
        let anonymous = MqttWrite { username: None, password: None, ..mqtt_write(None) };
        apply(&mut conn, &Change::PutMqtt(anonymous)).await.expect("saves");
        let row = crate::config_db::mqtt_output(&mut conn).await.expect("reads").expect("a row");
        assert!(row.password.is_none());
    }

    #[tokio::test]
    async fn mqtt_survives_snapshot_and_restore() {
        let pool = mqtt_memory().await;
        let mut conn = pool.acquire().await.expect("a connection");
        apply(&mut conn, &Change::PutMqtt(mqtt_write(Some("s3cret")))).await.expect("saves");
        let saved = snapshot(&mut conn).await.expect("snapshots");
        apply(&mut conn, &Change::DeleteMqtt).await.expect("deletes");
        assert!(crate::config_db::mqtt_output(&mut conn).await.expect("reads").is_none());
        restore(&mut conn, &saved).await.expect("restores");
        let row = crate::config_db::mqtt_output(&mut conn).await.expect("reads").expect("back");
        assert_eq!(row.host, "homeassistant.local");
        assert!(row.password.is_some());
    }
```

Check `restore`'s signature (`config_admin.rs:1411`) and adjust the call if it takes something other than `(&mut SqliteConnection, &[Change])`. Check that `tokio` is a dev-dependency of `mw-store` with `macros`. If the file's other async tests use a different attribute, use that one.

- [ ] **Step 4: Run them to see them fail**

Run: `cargo test -p mw-store mqtt_`
Expected: compile errors (`MqttWrite`, `Change::PutMqtt`, `config_db::mqtt_output` not defined).

- [ ] **Step 5: Implement the read (`config_db.rs`)**

After `aeris_account()` (around line 1871), add:

```rust
/// The `mqtt_output` row with its chosen stations.
#[derive(Debug, Clone)]
pub struct MqttOutputRow {
    /// The page's switch.
    pub enabled: bool,
    /// Broker host.
    pub host: String,
    /// Broker port; `None` is the default for `tls`.
    pub port: Option<i64>,
    /// Whether to use TLS.
    pub tls: bool,
    /// Username.
    pub username: Option<String>,
    /// Password.
    pub password: Option<SecretString>,
    /// Seconds between sends; `None` is the default.
    pub interval_seconds: Option<i64>,
    /// Seconds of silence before a station is offline; `None` is the default.
    pub stale_after_seconds: Option<i64>,
    /// Send every station.
    pub all_stations: bool,
    /// The chosen stations when `all_stations` is false, by `station_key`.
    pub stations: Vec<String>,
    /// ModernWeather's topic prefix; `None` is the default.
    pub topic_prefix: Option<String>,
    /// Home Assistant's discovery prefix; `None` is the default.
    pub discovery_prefix: Option<String>,
}

/// Read the MQTT output, or `None` if it was never set up.
pub async fn mqtt_output(
    conn: &mut sqlx::SqliteConnection,
) -> Result<Option<MqttOutputRow>, ConfigDbError> {
    let row = sqlx::query(
        "SELECT enabled, host, port, tls, username, password, interval_seconds, \
         stale_after_seconds, all_stations, topic_prefix, discovery_prefix \
         FROM mqtt_output WHERE id = 1",
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(|source| ConfigDbError::Query { what: "the MQTT output row", source })?;
    let Some(row) = row else {
        return Ok(None);
    };
    let stations: Vec<String> =
        sqlx::query_scalar("SELECT station_key FROM mqtt_station ORDER BY station_key")
            .fetch_all(&mut *conn)
            .await
            .map_err(|source| ConfigDbError::Query { what: "the MQTT stations", source })?;
    Ok(Some(MqttOutputRow {
        enabled: flag(&row, "enabled")?,
        host: row.get("host"),
        port: row.get("port"),
        tls: flag(&row, "tls")?,
        username: row.get("username"),
        password: row.get::<Option<String>, _>("password").map(SecretString::from),
        interval_seconds: row.get("interval_seconds"),
        stale_after_seconds: row.get("stale_after_seconds"),
        all_stations: flag(&row, "all_stations")?,
        stations,
        topic_prefix: row.get("topic_prefix"),
        discovery_prefix: row.get("discovery_prefix"),
    }))
}
```

- [ ] **Step 6: Implement the write (`config_admin.rs`)**

After `AerisWrite` (around line 357), add the struct. Use the same `#[derive(...)]` line `AerisWrite` has:

```rust
/// The MQTT output as the management API saves it.
pub struct MqttWrite {
    /// The page's switch.
    pub enabled: bool,
    /// Broker host.
    pub host: String,
    /// Broker port.
    pub port: Option<i64>,
    /// Whether to use TLS.
    pub tls: bool,
    /// Username. `None` clears the password too.
    pub username: Option<String>,
    /// A new password, or `None` to keep the stored one (no endpoint returns it).
    pub password: Option<String>,
    /// Seconds between sends.
    pub interval_seconds: Option<i64>,
    /// Seconds of silence before a station is offline.
    pub stale_after_seconds: Option<i64>,
    /// Send every station.
    pub all_stations: bool,
    /// The chosen stations, by `station_key`.
    pub stations: Vec<String>,
    /// Topic prefix.
    pub topic_prefix: Option<String>,
    /// Discovery prefix.
    pub discovery_prefix: Option<String>,
}
```

In `enum Change` (line 413), after `PairForecasts(...)`, add:

```rust
    /// Create or replace the MQTT output.
    PutMqtt(MqttWrite),
    /// Remove the MQTT output.
    DeleteMqtt,
```

In `as_str` (line 463), add:

```rust
            Change::PutMqtt(_) => "put_mqtt",
            Change::DeleteMqtt => "delete_mqtt",
```

In `apply`'s match (around line 595), add:

```rust
        Change::PutMqtt(w) => put_mqtt(conn, w).await,
        Change::DeleteMqtt => {
            exec(conn, sqlx::query("DELETE FROM mqtt_station"), "mqtt_station", "removing the MQTT stations").await?;
            exec(conn, sqlx::query("DELETE FROM mqtt_output WHERE id = 1"), "mqtt_output", "removing the MQTT output").await?;
            Ok(())
        }
```

(Match the surrounding arms' shape. If they end in `.map(|_| ())` or similar, do the same.)

After `put_aeris`, add:

```rust
async fn read_mqtt(conn: &mut SqliteConnection) -> Result<Option<MqttWrite>, ConfigAdminError> {
    let Some(r) = sqlx::query(
        "SELECT enabled, host, port, tls, username, password, interval_seconds, \
         stale_after_seconds, all_stations, topic_prefix, discovery_prefix \
         FROM mqtt_output WHERE id = 1",
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(|e| classify("mqtt_output", "reading the MQTT output", e))?
    else {
        return Ok(None);
    };
    let stations: Vec<String> =
        sqlx::query_scalar("SELECT station_key FROM mqtt_station ORDER BY station_key")
            .fetch_all(&mut *conn)
            .await
            .map_err(|e| classify("mqtt_station", "reading the MQTT stations", e))?;
    Ok(Some(MqttWrite {
        enabled: r.get::<i64, _>("enabled") != 0,
        host: r.get("host"),
        port: r.get("port"),
        tls: r.get::<i64, _>("tls") != 0,
        username: r.get("username"),
        password: r.get("password"),
        interval_seconds: r.get("interval_seconds"),
        stale_after_seconds: r.get("stale_after_seconds"),
        all_stations: r.get::<i64, _>("all_stations") != 0,
        stations,
        topic_prefix: r.get("topic_prefix"),
        discovery_prefix: r.get("discovery_prefix"),
    }))
}

async fn put_mqtt(conn: &mut SqliteConnection, w: &MqttWrite) -> Result<(), ConfigAdminError> {
    let kept = read_mqtt(conn).await?.and_then(|stored| stored.password);
    let password = if w.username.is_some() { w.password.clone().or(kept) } else { None };
    exec(
        conn,
        sqlx::query(
            "INSERT INTO mqtt_output (id, enabled, host, port, tls, username, password, \
             interval_seconds, stale_after_seconds, all_stations, topic_prefix, discovery_prefix) \
             VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT (id) DO UPDATE SET enabled = excluded.enabled, host = excluded.host, \
             port = excluded.port, tls = excluded.tls, username = excluded.username, \
             password = excluded.password, interval_seconds = excluded.interval_seconds, \
             stale_after_seconds = excluded.stale_after_seconds, \
             all_stations = excluded.all_stations, topic_prefix = excluded.topic_prefix, \
             discovery_prefix = excluded.discovery_prefix, updated_at = unixepoch()",
        )
        .bind(w.enabled)
        .bind(&w.host)
        .bind(w.port)
        .bind(w.tls)
        .bind(&w.username)
        .bind(&password)
        .bind(w.interval_seconds)
        .bind(w.stale_after_seconds)
        .bind(w.all_stations)
        .bind(&w.topic_prefix)
        .bind(&w.discovery_prefix),
        "mqtt_output",
        "saving the MQTT output",
    )
    .await?;
    exec(conn, sqlx::query("DELETE FROM mqtt_station"), "mqtt_station", "replacing the MQTT stations").await?;
    for key in &w.stations {
        exec(
            conn,
            sqlx::query("INSERT INTO mqtt_station (station_key) VALUES (?)").bind(key),
            "mqtt_station",
            "choosing a station for MQTT",
        )
        .await?;
    }
    Ok(())
}
```

In `snapshot` (line 1164), just before the final `Ok(out)` (line 1397), add:

```rust
    // Last, so its stations already exist when a restore replays it.
    if let Some(w) = read_mqtt(conn).await? {
        out.push(Change::PutMqtt(w));
    }
```

In `restore` (line 1411), change the list of tables it clears to:

```rust
["station_service", "mqtt_station", "uploader", "aeris_account", "mqtt_output", "website", "stations", "weather_database"]
```

In `crates/mw-store/src/lib.rs`, add `MqttWrite` to the `pub use crate::config_admin::{…}` list, and add `MqttOutputRow` wherever `AerisAccountRow` is re-exported (if it is). Otherwise callers use `mw_store::config_db::MqttOutputRow`.

- [ ] **Step 7: Run the tests**

Run: `cargo test -p mw-store mqtt_ && cargo test -p mw-store config_db::`
Expected: the three `mqtt_` tests pass, and every `config_db` migration test passes (including `re_running_a_migration_body_fails` and `no_conditional_ddl_under_migrations`).

- [ ] **Step 8: Commit**

```bash
git add migrations/config/20261206120000_mqtt_output.sql crates/mw-store/src
git commit -m "feat(store): mqtt_output and mqtt_station config tables"
```

---

### Task 15: Wire it into the binary

**Files:**
- Modify: `crates/modernweather/src/config.rs`
- Modify: `crates/modernweather/src/boot.rs`

- [ ] **Step 1: Add the `Config` fields and load them**

In `crates/modernweather/src/config.rs`, next to `pub aeris_account: …` (line 313), add:

```rust
    /// The MQTT output row, for the management view and `MqttConfig`.
    pub mqtt_output: Option<mw_store::config_db::MqttOutputRow>,
    /// The state `mqtt:fold` and `mqtt:publish` share. Set by `set_mqtt`, from `boot::Slots`.
    pub(crate) mqtt_shared: Option<Arc<mw_output::mqtt::Shared>>,
```

In `Config::load` (line 361), in the struct literal, add:

```rust
            mqtt_output: config_db::mqtt_output(&mut *conn).await?,
            mqtt_shared: None,
```

Add both fields to the hand-built `Config { … }` literals the compiler points to (known: `config.rs:1546` and `boot.rs:2202`), as `mqtt_output: None, mqtt_shared: None`.

After `set_snapshot` (line 482), add:

```rust
    /// Hand the configuration the MQTT state that outlives a re-plan.
    pub fn set_mqtt(&mut self, shared: Arc<mw_output::mqtt::Shared>) {
        self.mqtt_shared = Some(shared);
    }
```

- [ ] **Step 2: Implement `MqttConfig`**

After `impl mw_output::OutputConfig for Config` (line 991 and following), add:

```rust
impl mw_output::mqtt::MqttConfig for Config {
    fn mqtt_output(&self) -> Option<mw_output::mqtt::MqttOutput> {
        let row = self.mqtt_output.as_ref()?;
        Some(mw_output::mqtt::MqttOutput {
            enabled: row.enabled,
            settings: mw_output::mqtt::MqttSettings::from_raw(mw_output::mqtt::RawSettings {
                host: row.host.clone(),
                port: row.port,
                tls: row.tls,
                username: row.username.clone(),
                password: row.password.clone(),
                interval_seconds: row.interval_seconds,
                stale_after_seconds: row.stale_after_seconds,
                topic_prefix: row.topic_prefix.clone(),
                discovery_prefix: row.discovery_prefix.clone(),
            }),
        })
    }

    /// Every station, enabled or not, when all are sent: a switched-off station goes
    /// unavailable in Home Assistant rather than disappearing with its history.
    fn mqtt_stations(&self) -> Vec<mw_output::mqtt::MqttStation> {
        let Some(row) = self.mqtt_output.as_ref() else {
            return Vec::new();
        };
        self.stations
            .iter()
            .filter(|s| row.all_stations || row.stations.contains(&s.station_key))
            .map(|s| mw_output::mqtt::MqttStation {
                key: StationKey::new(s.station_key.as_str()),
                id: s.id,
                name: s.name.clone(),
                model: s.kind.clone(),
                zone: s.timezone.as_deref().and_then(|z| Zone::new(z).ok()),
                page: self
                    .websites
                    .iter()
                    .find(|w| {
                        w.primary_station_key.as_deref() == Some(s.station_key.as_str())
                            || w.snow_station_key.as_deref() == Some(s.station_key.as_str())
                    })
                    .map(|w| format!("https://{}/", w.hostname)),
            })
            .collect()
    }

    fn mqtt_shared(&self) -> Option<&Arc<mw_output::mqtt::Shared>> {
        self.mqtt_shared.as_ref()
    }

    fn mqtt_windows(&self) -> Option<&Arc<dyn mw_component::WindowedView>> {
        <Self as mw_output::OutputConfig>::windowed_view(self)
    }

    fn has_reading_stream(&self) -> bool {
        self.ingress.is_some()
    }

    fn software_version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }
}
```

`StationRow` names the type column `kind` (`config_db.rs:1493`). If `self.websites` holds a type other than `config_db::WebsiteRow`, use that type's hostname and station fields.

- [ ] **Step 3: Keep `Shared` in `Slots` and attach it**

In `crates/modernweather/src/boot.rs`, add a field to `struct Slots` (line 867):

```rust
    /// The MQTT output's shared state. Never rebuilt, so a saved change keeps today's high,
    /// low and gust and the publisher's status.
    mqtt: Arc<mw_output::mqtt::Shared>,
```

In `Slots::new()` add `mqtt: mw_output::mqtt::Shared::new(),`, and add the accessor:

```rust
    /// The MQTT output's shared state.
    pub(crate) fn mqtt(&self) -> Arc<mw_output::mqtt::Shared> {
        Arc::clone(&self.mqtt)
    }
```

In `assemble` (line 1470), as its first line:

```rust
    cfg.set_mqtt(slots.mqtt());
```

- [ ] **Step 4: Register the components**

After the `Aeris` registrar (line 446), add:

```rust
#[derive(Debug)]
struct Mqtt;

impl Registrar<Config> for Mqtt {
    fn name(&self) -> &'static str {
        "mw-output (the MQTT output)"
    }

    fn register(
        &self,
        cfg: &Config,
        out: &mut Vec<mw_component::ComponentSpec>,
    ) -> Result<(), RegisterError> {
        mw_output::mqtt::register(cfg, out)
            .map_err(|e| RegisterError::new(mw_types::DisplayChain(&e).to_string()))
    }
}
```

In `REGISTRARS` (line 93), add `&Mqtt` after `&Aeris`.

- [ ] **Step 5: Build and run the binary's tests**

Run: `cargo build -p modernweather && cargo test -p modernweather`
Expected: builds, and tests pass. On macOS the known flaky `tests/auth.rs` `first_run_prints…` test may fail; re-run it alone before concluding anything.

- [ ] **Step 6: Commit**

```bash
git add crates/modernweather/src/config.rs crates/modernweather/src/boot.rs
git commit -m "feat(mqtt): plan the MQTT output from the configuration"
```

---

### Task 16: Broker tests against Mosquitto

**Files:**
- Create: `ci/mqtt/mosquitto.conf`
- Create: `ci/mqtt/run-tests.sh`
- Create: `crates/mw-output/tests/mqtt_broker.rs`
- Modify: `.github/workflows/full.yml`

- [ ] **Step 1: The broker configuration and script**

`ci/mqtt/mosquitto.conf`:

```
listener 1883
allow_anonymous false
password_file /mosquitto/config/passwd
persistence false
```

`ci/mqtt/run-tests.sh`:

```bash
#!/usr/bin/env bash
# Runs the MQTT broker tests (crates/mw-output/tests/mqtt_broker.rs) against Mosquitto in
# Docker, with password authentication on. The image is small (about 10 MB).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
name=mw-mqtt-tests
port=${MW_MQTT_PORT:-18830}
work=$(mktemp -d)

cleanup() {
  docker rm -f "$name" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

cp "$here/mosquitto.conf" "$work/mosquitto.conf"
docker run --rm -v "$work:/work" eclipse-mosquitto:2 \
  mosquitto_passwd -b -c /work/passwd modernweather test-password
chmod 0644 "$work/passwd"

docker rm -f "$name" >/dev/null 2>&1 || true
docker run -d --name "$name" -p "127.0.0.1:$port:1883" \
  -v "$work/mosquitto.conf:/mosquitto/config/mosquitto.conf:ro" \
  -v "$work/passwd:/mosquitto/config/passwd:ro" \
  eclipse-mosquitto:2 >/dev/null

for _ in $(seq 1 30); do
  if docker logs "$name" 2>&1 | grep -q "running"; then break; fi
  sleep 1
done

MW_MQTT_TESTS="127.0.0.1:$port" \
  cargo test -p mw-output --test mqtt_broker -- --ignored --test-threads=1
```

Run: `chmod +x ci/mqtt/run-tests.sh`

- [ ] **Step 2: Write the tests**

`crates/mw-output/tests/mqtt_broker.rs`:

```rust
//! The MQTT output against a real Mosquitto. Run with `ci/mqtt/run-tests.sh`.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use mw_component::{ComponentId, Cx, Generation, Serve, Tick};
use mw_output::mqtt::{
    client_options, test_connection, MqttSettings, MqttStation, Publisher, PublisherParts,
    RawSettings, Retire, Shared, Trouble,
};
use mw_types::{Reading, StationKey};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, Publish, QoS};
use secrecy::SecretString;
use tokio_util::sync::CancellationToken;

const IGNORE: &str = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh";
const USER: &str = "modernweather";
const PASSWORD: &str = "test-password";

fn broker() -> (String, u16) {
    let addr = std::env::var("MW_MQTT_TESTS")
        .expect("MW_MQTT_TESTS is not set; run ci/mqtt/run-tests.sh");
    let (host, port) = addr.rsplit_once(':').expect("MW_MQTT_TESTS is host:port");
    (host.to_string(), port.parse().expect("a port"))
}

fn settings(password: &str, test: &str) -> MqttSettings {
    let (host, port) = broker();
    let mut s = MqttSettings::from_raw(RawSettings {
        host,
        port: Some(i64::from(port)),
        username: Some(USER.into()),
        password: Some(SecretString::from(password.to_string())),
        topic_prefix: Some(format!("mw-{test}")),
        discovery_prefix: Some(format!("ha-{test}")),
        ..RawSettings::default()
    });
    s.interval = Duration::from_secs(1);
    s
}

fn cx(id: &str) -> (Cx, CancellationToken) {
    let (_tx, rx) = tokio::sync::watch::channel(Generation::ZERO);
    let token = CancellationToken::new();
    let cx = Cx::new(ComponentId::new(id).expect("valid"), token.clone(), Generation::ZERO, rx);
    (cx, token)
}

fn backyard_publisher(s: &MqttSettings) -> Box<Publisher> {
    let shared = Shared::new();
    let reading = Arc::new(Reading { time: Utc::now(), out_temp: Some(41.2), ..Reading::default() });
    shared.fold(&StationKey::new("backyard"), &reading, Utc::now(), None);
    Box::new(Publisher::new(PublisherParts {
        id: ComponentId::new("mqtt:publish").expect("valid"),
        settings: s.clone(),
        stations: vec![MqttStation {
            key: StationKey::new("backyard"),
            id: 3,
            name: "Backyard".into(),
            model: "davis".into(),
            zone: None,
            page: None,
        }],
        shared,
        windows: None,
        version: "test",
    }))
}

fn watcher_options(name: &str) -> MqttOptions {
    let (host, port) = broker();
    let mut o = MqttOptions::new(name.replace('/', "-"), host, port);
    o.set_credentials(USER, PASSWORD);
    o
}

/// Everything published on `topic` within `within`, retained copies first.
async fn watch(topic: String, within: Duration) -> Vec<Publish> {
    let (client, mut events) = AsyncClient::new(watcher_options(&format!("watch-{topic}")), 16);
    let mut got = Vec::new();
    let collect = async {
        loop {
            match events.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    client.subscribe(topic.clone(), QoS::AtLeastOnce).await.expect("subscribes");
                }
                Ok(Event::Incoming(Packet::Publish(p))) => got.push(p),
                Ok(_) => {}
                Err(e) => panic!("the watcher lost the broker: {e}"),
            }
        }
    };
    let _ = tokio::time::timeout(within, collect).await;
    got
}

/// Publish one message and wait for the broker to acknowledge it.
async fn say(topic: String, payload: &'static str, retain: bool) {
    let (client, mut events) = AsyncClient::new(watcher_options(&format!("say-{topic}")), 4);
    let talk = async {
        loop {
            match events.poll().await.expect("connected") {
                Event::Incoming(Packet::ConnAck(_)) => {
                    client.try_publish(topic.clone(), QoS::AtLeastOnce, retain, payload).expect("queued");
                }
                Event::Incoming(Packet::PubAck(_)) => break,
                _ => {}
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), talk).await.expect("acknowledged");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn state_arrives_retained_on_the_interval() {
    let _ = IGNORE;
    let s = settings(PASSWORD, "state");
    let (cx, token) = cx("mqtt:publish");
    let check = async {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let got = watch(s.topics.state(3), Duration::from_secs(2)).await;
        token.cancel();
        got
    };
    let (served, got) = tokio::join!(backyard_publisher(&s).serve(cx), check);
    served.expect("stops cleanly");
    let first = got.first().expect("a state message");
    assert!(first.retain, "the first copy a new subscriber gets is the retained one");
    let body: serde_json::Value = serde_json::from_slice(&first.payload).expect("JSON");
    assert_eq!(body["out_temp"], serde_json::json!(41.2));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn a_dropped_connection_publishes_the_last_will() {
    let s = settings(PASSWORD, "will");
    let watching = watch(s.topics.status(), Duration::from_secs(5));
    let dropping = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let (client, mut events) = AsyncClient::new(client_options(&s, "publisher", true), 8);
        loop {
            if let Event::Incoming(Packet::ConnAck(_)) = events.poll().await.expect("connects") {
                break;
            }
        }
        client.try_publish(s.topics.status(), QoS::AtLeastOnce, true, "online").expect("queued");
        for _ in 0..3 {
            let _ = tokio::time::timeout(Duration::from_millis(300), events.poll()).await;
        }
        // Closing the socket with no DISCONNECT is what a crash looks like to the broker.
        drop(events);
        drop(client);
    };
    let (got, ()) = tokio::join!(watching, dropping);
    let payloads: Vec<Vec<u8>> = got.iter().map(|p| p.payload.to_vec()).collect();
    assert!(payloads.contains(&b"offline".to_vec()), "{payloads:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn home_assistant_coming_online_resends_discovery() {
    let s = settings(PASSWORD, "restart");
    let (cx, token) = cx("mqtt:publish");
    let check = async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let trigger = async {
            tokio::time::sleep(Duration::from_millis(1000)).await;
            say(s.topics.home_assistant_status(), "online", false).await;
        };
        let (got, ()) = tokio::join!(watch(s.topics.discovery(3), Duration::from_secs(4)), trigger);
        token.cancel();
        got
    };
    let (served, got) = tokio::join!(backyard_publisher(&s).serve(cx), check);
    served.expect("stops cleanly");
    assert!(got.iter().any(|p| p.retain), "the retained discovery message");
    assert!(got.iter().any(|p| !p.retain), "a fresh copy after Home Assistant came online");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn a_wrong_password_is_a_credentials_refusal() {
    let outcome = test_connection(&settings("wrong", "auth")).await;
    assert!(matches!(outcome, Err(t) if t.is_credentials()), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn switching_off_removes_the_device() {
    let s = settings(PASSWORD, "retire");
    let (cx, token) = cx("mqtt:publish");
    let stop = async {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        token.cancel();
    };
    let (served, ()) = tokio::join!(backyard_publisher(&s).serve(cx), stop);
    served.expect("stops cleanly");
    let before = watch(s.topics.discovery(3), Duration::from_secs(1)).await;
    assert!(before.iter().any(|p| !p.payload.is_empty()), "the device was published");

    let (cx, _token) = cx("mqtt:retire");
    let mut retire = Retire::new(ComponentId::new("mqtt:retire").expect("valid"), s.clone());
    retire.tick(&cx).await.expect("cleans up");

    let after = watch(s.topics.discovery(3), Duration::from_secs(1)).await;
    assert!(after.iter().all(|p| p.payload.is_empty()), "no device is left: {after:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Mosquitto broker; run ci/mqtt/run-tests.sh"]
async fn test_connection_says_what_went_wrong() {
    assert_eq!(test_connection(&settings(PASSWORD, "ok")).await, Ok(()));

    let mut nowhere = settings(PASSWORD, "nowhere");
    nowhere.port = 1;
    assert_eq!(test_connection(&nowhere).await, Err(Trouble::Unreachable));

    let mut tls_to_plain = settings(PASSWORD, "tls");
    tls_to_plain.tls = true;
    assert_eq!(test_connection(&tls_to_plain).await, Err(Trouble::Tls));
}
```

`tokio-util` and `tokio` (with `macros` and `rt-multi-thread`) are already dev-dependencies of `mw-output`. `serde_json`, `chrono`, `secrecy` and `rumqttc` are normal dependencies, so integration tests can use them. Delete the `const IGNORE` and the `let _ = IGNORE;` line if clippy calls them pointless. They exist only to keep the reason string in one place for a reader.

- [ ] **Step 3: Run them**

Run: `ci/mqtt/run-tests.sh`
Expected: `test result: ok. 6 passed`. If `a_wrong_password_is_a_credentials_refusal` fails with `Unreachable`, Mosquitto closed the socket instead of sending a CONNACK. Look at `docker logs mw-mqtt-tests` before changing `classify`.

Run: `cargo test -p mw-output --test mqtt_broker`
Expected: `6 ignored` (the default test run does not need a broker).

- [ ] **Step 4: Add the on-demand CI job**

In `.github/workflows/full.yml`, add a job modelled on the existing "database tests (real TimescaleDB)" job (same `runs-on`, checkout, toolchain and cache steps), with this run step:

```yaml
      - name: MQTT broker tests (Mosquitto)
        run: ci/mqtt/run-tests.sh
```

- [ ] **Step 5: Commit**

```bash
git add ci/mqtt crates/mw-output/tests/mqtt_broker.rs .github/workflows/full.yml
git commit -m "test(mqtt): broker tests against Mosquitto"
```

---

### Task 17: The management API

**Files:**
- Create: `crates/mw-api-mgmt/src/mqtt.rs`
- Modify: `crates/mw-api-mgmt/src/lib.rs` (`pub mod mqtt;`)
- Modify: `crates/mw-api-mgmt/src/change.rs`
- Modify: `crates/mw-api-mgmt/src/view.rs`
- Modify: `crates/mw-api-mgmt/src/routes.rs`
- Modify: `crates/mw-api-mgmt/src/display.rs`

- [ ] **Step 1: Write the failing tests**

`crates/mw-api-mgmt/src/mqtt.rs`, starting with its tests:

```rust
//! The MQTT output's resource: what the page sends and gets back, and the probe the binary
//! implements for Test and Find Home Assistant (this crate may not reach a broker itself).

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> MqttInput {
        MqttInput { enabled: true, host: "homeassistant.local".into(), ..MqttInput::default() }
    }

    fn fields(input: &MqttInput) -> Vec<String> {
        input.problems().into_iter().map(|e| e.field).collect()
    }

    #[test]
    fn a_host_is_enough() {
        assert!(good().problems().is_empty());
    }

    #[test]
    fn each_problem_names_its_field() {
        assert_eq!(fields(&MqttInput { host: " ".into(), ..good() }), vec!["host"]);
        assert_eq!(fields(&MqttInput { port: Some(70000), ..good() }), vec!["port"]);
        assert_eq!(fields(&MqttInput { interval_seconds: Some(2), ..good() }), vec!["interval_seconds"]);
        assert_eq!(fields(&MqttInput { stale_after_seconds: Some(0), ..good() }), vec!["stale_after_seconds"]);
        assert_eq!(fields(&MqttInput { topic_prefix: Some("a/#".into()), ..good() }), vec!["topic_prefix"]);
        assert_eq!(fields(&MqttInput { discovery_prefix: Some("/ha".into()), ..good() }), vec!["discovery_prefix"]);
        assert_eq!(fields(&MqttInput { all_stations: false, ..good() }), vec!["stations"]);
        assert_eq!(
            fields(&MqttInput { password: Some("x".into()), username: None, ..good() }),
            vec!["username"]
        );
    }
}
```

`FieldError`'s field may be named differently than `field` (see `crates/mw-api-mgmt/src/error.rs:37`). Use its real name in `fields()`.

- [ ] **Step 2: Run them to see them fail**

Add `pub mod mqtt;` to `crates/mw-api-mgmt/src/lib.rs`.
Run: `cargo test -p mw-api-mgmt mqtt::`
Expected: compile errors.

- [ ] **Step 3: Implement the types, checks and probe trait**

Insert above the tests in `mqtt.rs`:

```rust
use mw_component::BoxFuture;

use crate::error::FieldError;
use crate::view::Credential;

fn yes() -> bool {
    true
}

/// What the MQTT page saves, and what Test connects with.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct MqttInput {
    /// The switch.
    #[serde(default)]
    pub enabled: bool,
    /// Broker address.
    #[serde(default)]
    pub host: String,
    /// Broker port. Omit for 1883, or 8883 with `tls`.
    #[serde(default)]
    pub port: Option<i64>,
    /// Use a secure connection.
    #[serde(default)]
    pub tls: bool,
    /// Username.
    #[serde(default)]
    pub username: Option<String>,
    /// A new password. Omit to keep the stored one.
    #[serde(default)]
    pub password: Option<String>,
    /// Seconds between sends. Omit for 30.
    #[serde(default)]
    pub interval_seconds: Option<i64>,
    /// Seconds of silence before a station shows as unavailable. Omit for 300.
    #[serde(default)]
    pub stale_after_seconds: Option<i64>,
    /// Send every station.
    #[serde(default = "yes")]
    pub all_stations: bool,
    /// The chosen stations when `all_stations` is false, by key.
    #[serde(default)]
    pub stations: Vec<String>,
    /// ModernWeather's topic prefix. Omit for `modernweather`.
    #[serde(default)]
    pub topic_prefix: Option<String>,
    /// Home Assistant's discovery prefix. Omit for `homeassistant`.
    #[serde(default)]
    pub discovery_prefix: Option<String>,
}

impl Default for MqttInput {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: None,
            tls: false,
            username: None,
            password: None,
            interval_seconds: None,
            stale_after_seconds: None,
            all_stations: true,
            stations: Vec::new(),
            topic_prefix: None,
            discovery_prefix: None,
        }
    }
}

/// The MQTT output as stored. The password is never returned.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct MqttView {
    /// The switch.
    pub enabled: bool,
    /// Broker address.
    pub host: String,
    /// Broker port, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<i64>,
    /// Secure connection.
    pub tls: bool,
    /// Username.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Whether a password is stored.
    pub password: Credential,
    /// Seconds between sends, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval_seconds: Option<i64>,
    /// Seconds before unavailable, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale_after_seconds: Option<i64>,
    /// Send every station.
    pub all_stations: bool,
    /// The chosen stations.
    pub stations: Vec<String>,
    /// Topic prefix, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic_prefix: Option<String>,
    /// Discovery prefix, if not the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery_prefix: Option<String>,
}

/// What Test found.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct MqttTestResult {
    /// Connected.
    pub ok: bool,
    /// One sentence, shown as is.
    pub sentence: String,
}

/// What Find Home Assistant found.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct FoundHomeAssistant {
    /// Its address, or null when nothing answered.
    pub host: Option<String>,
}

/// The page's traffic light.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct MqttStatusView {
    /// `off`, `green`, `amber` or `red`.
    pub light: String,
    /// One sentence, shown as is.
    pub sentence: String,
    /// When the last state message went out.
    pub last_sent: Option<chrono::DateTime<chrono::Utc>>,
}

/// Reaching the broker and the network, which this crate may not do itself. The binary
/// implements it (`crates/modernweather/src/mqtt_probe.rs`).
pub trait MqttProbe: Send + Sync + 'static {
    /// Connect with `input` (the stored password when `input.password` is empty) and report.
    fn test<'a>(&'a self, input: &'a MqttInput) -> BoxFuture<'a, MqttTestResult>;
    /// Browse the local network for Home Assistant for a few seconds.
    fn find_home_assistant(&self) -> BoxFuture<'_, FoundHomeAssistant>;
    /// The publisher's traffic light.
    fn status(&self) -> MqttStatusView;
}

fn bad_prefix(prefix: &Option<String>) -> bool {
    prefix.as_deref().map(str::trim).filter(|p| !p.is_empty()).is_some_and(|p| {
        p.starts_with('/')
            || p.ends_with('/')
            || p.contains("//")
            || !p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'))
    })
}

impl MqttInput {
    /// Field problems, in the owner's words. Never a connection check: an unreachable
    /// broker must not stop a save.
    pub fn problems(&self) -> Vec<FieldError> {
        let mut out = Vec::new();
        if self.host.trim().is_empty() {
            out.push(FieldError::new("host", "Enter the address of your MQTT broker, for example homeassistant.local."));
        }
        if self.port.is_some_and(|p| !(1..=65_535).contains(&p)) {
            out.push(FieldError::new("port", "Enter a port between 1 and 65535."));
        }
        if self.interval_seconds.is_some_and(|s| s < 5) {
            out.push(FieldError::new("interval_seconds", "The shortest interval is 5 seconds."));
        }
        if self.stale_after_seconds.is_some_and(|s| s < 1) {
            out.push(FieldError::new("stale_after_seconds", "Enter a number of seconds above zero."));
        }
        if bad_prefix(&self.topic_prefix) {
            out.push(FieldError::new("topic_prefix", "Use letters, numbers, - and _, with / between parts."));
        }
        if bad_prefix(&self.discovery_prefix) {
            out.push(FieldError::new("discovery_prefix", "Use letters, numbers, - and _, with / between parts."));
        }
        if !self.all_stations && self.stations.is_empty() {
            out.push(FieldError::new("stations", "Choose at least one station, or send all of them."));
        }
        if self.password.as_deref().is_some_and(|p| !p.is_empty())
            && self.username.as_deref().is_none_or(|u| u.trim().is_empty())
        {
            out.push(FieldError::new("username", "Enter the username that goes with this password."));
        }
        out
    }
}
```

`Credential` lives in `crate::view` (line 39). Check that `chrono` is a dependency of `mw-api-mgmt` (`ComponentView.since` suggests it is). If it is not, make `last_sent` an `Option<String>` holding RFC 3339 text.

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test -p mw-api-mgmt mqtt::`
Expected: 2 passed.

- [ ] **Step 5: Add the `Change` variants**

In `crates/mw-api-mgmt/src/change.rs`, in `enum Change` (lines 398–475), after `DeleteForecasts,`:

```rust
    /// Create or replace the MQTT output.
    PutMqtt {
        /// The settings.
        mqtt: crate::mqtt::MqttInput,
    },
    /// Remove the MQTT output.
    DeleteMqtt,
```

In `as_str` add `Change::PutMqtt { .. } => "put_mqtt", Change::DeleteMqtt => "delete_mqtt",`. In `problems()` add `Change::PutMqtt { mqtt } => mqtt.problems(),` and `Change::DeleteMqtt => Vec::new(),`. In `warnings()` add arms returning `Vec::new()`, in the same form the forecasts arms use.

- [ ] **Step 6: Add the view field**

In `crates/mw-api-mgmt/src/view.rs`, in `ConfigView` (line 439), after `forecasts`:

```rust
    /// The MQTT output, if it was set up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mqtt: Option<crate::mqtt::MqttView>,
```

- [ ] **Step 7: Add the probe and routes**

In `crates/mw-api-mgmt/src/routes.rs`:

Next to `gauge: Option<Arc<dyn GaugeProbe>>` on `Mgmt` (line 95), add:

```rust
    mqtt: Option<Arc<dyn crate::mqtt::MqttProbe>>,
```

Initialise it to `None` wherever `gauge` is initialised, and add, after `with_gauge_probe` (line 147):

```rust
    /// Attach the MQTT probe: Test, Find Home Assistant and the status light.
    #[must_use]
    pub fn with_mqtt_probe(mut self, mqtt: Arc<dyn crate::mqtt::MqttProbe>) -> Self {
        self.mqtt = Some(mqtt);
        self
    }
```

In `configured()` (line 199), after the forecasts route:

```rust
        .route("/api/v1/mqtt", get(get_mqtt).put(put_mqtt).delete(delete_mqtt))
        .route("/api/v1/mqtt/test", post(test_mqtt))
        .route("/api/v1/mqtt/find-home-assistant", get(find_home_assistant))
        .route("/api/v1/mqtt/status", get(mqtt_status))
```

(Import `post` from `axum::routing` if it is not already.)

Handlers, after `delete_forecasts`:

```rust
#[utoipa::path(get, path = "/api/v1/mqtt", tag = "services",
    responses((status = 200, description = "The MQTT output", body = crate::mqtt::MqttView),
              (status = 404, description = "The MQTT output is not set up", body = ErrorBody)))]
async fn get_mqtt(State(s): State<Arc<Mgmt>>) -> Reply<crate::mqtt::MqttView> {
    let cfg = s.admin.read().await?;
    cfg.mqtt.map(Json).ok_or(ApiError::NotFound { what: "MQTT output", id: "1".to_string() })
}

#[utoipa::path(put, path = "/api/v1/mqtt", tag = "services", request_body = crate::mqtt::MqttInput,
    responses((status = 200, description = "Saved, with what starts or restarts", body = Applied),
              (status = 422, description = "The page has problems, by field", body = ErrorBody)))]
async fn put_mqtt(State(s): State<Arc<Mgmt>>, Body(mqtt): Body<crate::mqtt::MqttInput>) -> Reply<Applied> {
    save(&s, Change::PutMqtt { mqtt }).await
}

#[utoipa::path(delete, path = "/api/v1/mqtt", tag = "services",
    responses((status = 200, description = "Removed", body = Applied)))]
async fn delete_mqtt(State(s): State<Arc<Mgmt>>) -> Reply<Applied> {
    save(&s, Change::DeleteMqtt).await
}

fn mqtt_probe(s: &Mgmt) -> Result<&Arc<dyn crate::mqtt::MqttProbe>, ApiError> {
    s.mqtt.as_ref().ok_or(ApiError::Unsupported {
        summary: "This server cannot reach an MQTT broker.".to_string(),
    })
}

#[utoipa::path(post, path = "/api/v1/mqtt/test", tag = "services", request_body = crate::mqtt::MqttInput,
    responses((status = 200, description = "Whether the broker accepted these settings; a failure is a 200 with ok false", body = crate::mqtt::MqttTestResult)))]
async fn test_mqtt(State(s): State<Arc<Mgmt>>, Body(input): Body<crate::mqtt::MqttInput>) -> Reply<crate::mqtt::MqttTestResult> {
    Ok(Json(mqtt_probe(&s)?.test(&input).await))
}

#[utoipa::path(get, path = "/api/v1/mqtt/find-home-assistant", tag = "services",
    responses((status = 200, description = "Home Assistant's address, or null", body = crate::mqtt::FoundHomeAssistant)))]
async fn find_home_assistant(State(s): State<Arc<Mgmt>>) -> Reply<crate::mqtt::FoundHomeAssistant> {
    Ok(Json(mqtt_probe(&s)?.find_home_assistant().await))
}

#[utoipa::path(get, path = "/api/v1/mqtt/status", tag = "services",
    responses((status = 200, description = "The traffic light", body = crate::mqtt::MqttStatusView)))]
async fn mqtt_status(State(s): State<Arc<Mgmt>>) -> Reply<crate::mqtt::MqttStatusView> {
    Ok(Json(mqtt_probe(&s)?.status()))
}
```

Add the six handlers to the `#[derive(utoipa::OpenApi)] paths(…)` list (line 295), and add `crate::mqtt::MqttInput, crate::mqtt::MqttView, crate::mqtt::MqttTestResult, crate::mqtt::FoundHomeAssistant, crate::mqtt::MqttStatusView` to `components(schemas(…))` (line 349).

If `ApiError::Unsupported` has more fields than `summary` (`error.rs:76`), fill them as `get_station_device` (line 1384) does.

- [ ] **Step 8: Give the components a display name**

In `crates/mw-api-mgmt/src/display.rs`, in the `describe` match (around line 344), add next to the `"aeris"` arm:

```rust
            "mqtt" => self.upload("Home Assistant", "/share/home-assistant", rest),
```

If `thing_in_sentence` (line 187) has per-kind arms, add `"mqtt" => "the Home Assistant output"` in its form.

- [ ] **Step 9: Build the crate and its tests**

Run: `cargo test -p mw-api-mgmt`
Expected: passes. Any `ConfigView { … }` literal the compiler names gets `mqtt: None`.

- [ ] **Step 10: Commit**

```bash
git add crates/mw-api-mgmt/src
git commit -m "feat(mgmt): MQTT output resource, test, find and status endpoints"
```

---

### Task 18: Binary side of the management API, and the schema

**Files:**
- Create: `crates/modernweather/src/mqtt_probe.rs`
- Modify: `crates/modernweather/src/main.rs` (add `mod mqtt_probe;` next to `mod gauge;`; it may be in `lib.rs`)
- Modify: `crates/modernweather/src/view.rs`
- Modify: `crates/modernweather/src/boot.rs` (line 2040)
- Regenerate: `generated/openapi/management.json`, `generated/ts/mgmt-api.d.ts`

- [ ] **Step 1: The view and the change translation**

In `crates/modernweather/src/view.rs`, add next to `fn forecasts(cfg)` (line 256):

```rust
fn mqtt(cfg: &Config) -> Option<mw_api_mgmt::mqtt::MqttView> {
    let row = cfg.mqtt_output.as_ref()?;
    Some(mw_api_mgmt::mqtt::MqttView {
        enabled: row.enabled,
        host: row.host.clone(),
        port: row.port,
        tls: row.tls,
        username: row.username.clone(),
        password: Credential::of(row.password.as_ref()),
        interval_seconds: row.interval_seconds,
        stale_after_seconds: row.stale_after_seconds,
        all_stations: row.all_stations,
        stations: row.stations.clone(),
        topic_prefix: row.topic_prefix.clone(),
        discovery_prefix: row.discovery_prefix.clone(),
    })
}
```

In `of()` (line 67), set `mqtt: mqtt(cfg),` in the `ConfigView` literal.

In `into_store_change` (line 311), next to the forecasts arms (line 358):

```rust
        ApiChange::PutMqtt { mqtt } => mw_store::Change::PutMqtt(mw_store::MqttWrite {
            enabled: mqtt.enabled,
            host: mqtt.host.trim().to_string(),
            port: mqtt.port,
            tls: mqtt.tls,
            username: blank_to_none(&mqtt.username),
            // Secret: an empty box means "keep the stored one".
            password: mqtt.password.clone().filter(|v| !v.is_empty()),
            interval_seconds: mqtt.interval_seconds,
            stale_after_seconds: mqtt.stale_after_seconds,
            all_stations: mqtt.all_stations,
            stations: mqtt.stations.clone(),
            topic_prefix: blank_to_none(&mqtt.topic_prefix),
            discovery_prefix: blank_to_none(&mqtt.discovery_prefix),
        }),
        ApiChange::DeleteMqtt => mw_store::Change::DeleteMqtt,
```

- [ ] **Step 2: The probe**

`crates/modernweather/src/mqtt_probe.rs`:

```rust
//! `mw_api_mgmt::mqtt::MqttProbe`, over `mw_output::mqtt`. The management API may not reach
//! a broker or read SQLite itself; the binary is where the two meet (§1.3 rule 1).

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use mw_api_mgmt::mqtt::{FoundHomeAssistant, MqttInput, MqttProbe, MqttStatusView, MqttTestResult};
use mw_component::BoxFuture;
use mw_output::mqtt::{MqttSettings, RawSettings, Shared};
use secrecy::SecretString;
use sqlx::SqlitePool;
use tracing::warn;

const FIND_FOR: Duration = Duration::from_secs(3);

/// The MQTT probe.
#[derive(Debug, Clone)]
pub(crate) struct MqttProbes {
    pool: SqlitePool,
    shared: Arc<Shared>,
}

impl MqttProbes {
    pub(crate) fn new(pool: SqlitePool, shared: Arc<Shared>) -> Self {
        Self { pool, shared }
    }

    /// The stored password, for a Test whose password box was left empty.
    async fn stored_password(&self) -> Option<SecretString> {
        let mut conn = match self.pool.acquire().await {
            Ok(c) => c,
            Err(e) => {
                warn!(error = %e, "could not read the stored MQTT password for a test");
                return None;
            }
        };
        match mw_store::config_db::mqtt_output(&mut conn).await {
            Ok(row) => row.and_then(|r| r.password),
            Err(e) => {
                warn!(error = %e, "could not read the stored MQTT password for a test");
                None
            }
        }
    }
}

impl MqttProbe for MqttProbes {
    fn test<'a>(&'a self, input: &'a MqttInput) -> BoxFuture<'a, MqttTestResult> {
        Box::pin(async move {
            let typed = input.password.clone().filter(|p| !p.is_empty()).map(SecretString::from);
            let password = match typed {
                Some(p) => Some(p),
                None => self.stored_password().await,
            };
            let settings = MqttSettings::from_raw(RawSettings {
                host: input.host.clone(),
                port: input.port,
                tls: input.tls,
                username: input.username.clone(),
                password,
                ..RawSettings::default()
            });
            match mw_output::mqtt::test_connection(&settings).await {
                Ok(()) => MqttTestResult { ok: true, sentence: "Connected.".to_string() },
                Err(trouble) => MqttTestResult { ok: false, sentence: trouble.sentence(&settings.host) },
            }
        })
    }

    fn find_home_assistant(&self) -> BoxFuture<'_, FoundHomeAssistant> {
        Box::pin(async move {
            FoundHomeAssistant { host: mw_output::mqtt::find_home_assistant(FIND_FOR).await }
        })
    }

    fn status(&self) -> MqttStatusView {
        let v = self.shared.status(Utc::now());
        MqttStatusView { light: v.light.as_str().to_string(), sentence: v.sentence, last_sent: v.last_sent }
    }
}
```

Add `mod mqtt_probe;` next to `mod gauge;`.

- [ ] **Step 3: Wire it**

In `crates/modernweather/src/boot.rs` at line 2040, extend the builder chain:

```rust
    .with_gauge_probe(Arc::new(crate::gauge::Gauges::new(pool.clone())))
    .with_mqtt_probe(Arc::new(crate::mqtt_probe::MqttProbes::new(pool.clone(), slots.mqtt())));
```

`slots` is created at line 1872, in the same function. If the builder is built somewhere `slots` is out of scope, take `let mqtt_shared = slots.mqtt();` where it is in scope and pass that through.

- [ ] **Step 4: Build, test and regenerate the schema**

Run: `cargo build -p modernweather && cargo test -p modernweather`
Expected: passes (same macOS caveat as Task 15).

Run: `cargo xtask mgmt-schema`
Expected: `generated/openapi/management.json` and `generated/ts/mgmt-api.d.ts` change, and both mention `MqttInput`.

Run: `cargo xtask gate mgmt-schema-drift`
Expected: passes.

- [ ] **Step 5: Commit**

```bash
git add crates/modernweather/src generated/openapi/management.json generated/ts/mgmt-api.d.ts
git commit -m "feat(mgmt): wire the MQTT probe and regenerate the API schema"
```

---

### Task 19: The page (`/share/home-assistant`)

**Files:**
- Create: `ui/src/lib/mqtt.ts`
- Create: `ui/tests/unit/mqtt.test.ts`
- Create: `ui/src/routes/share/home-assistant/+page.svelte`
- Modify: `ui/src/lib/copy/share.ts`
- Modify: `ui/src/lib/live/config.svelte.ts`
- Modify: `ui/src/lib/pages.ts` (lines 33–41)
- Modify: `ui/src/routes/share/+page.svelte` (`componentFor`)

- [ ] **Step 1: Write the failing tests**

`ui/tests/unit/mqtt.test.ts`:

```ts
import { describe, expect, it } from 'vitest';
import {
  emptyForm,
  fromView,
  intervalProblem,
  portAfterTlsChange,
  toInput,
  tone
} from '../../src/lib/mqtt';
import type { Schemas } from '../../src/lib/api/client';

describe('the MQTT form', () => {
  it('starts with the defaults and every station', () => {
    const f = emptyForm();
    expect(f.port).toBe('1883');
    expect(f.interval).toBe('30');
    expect(f.allStations).toBe(true);
  });

  it('swaps the default port when TLS changes, and leaves a custom port alone', () => {
    expect(portAfterTlsChange('1883', true)).toBe('8883');
    expect(portAfterTlsChange('8883', false)).toBe('1883');
    expect(portAfterTlsChange('', true)).toBe('8883');
    expect(portAfterTlsChange('1999', true)).toBe('1999');
  });

  it('sends an empty password as null, which keeps the stored one', () => {
    const input = toInput({ ...emptyForm(), host: ' ha.local ', username: 'mw', password: '' });
    expect(input.host).toBe('ha.local');
    expect(input.password).toBeNull();
    expect(input.username).toBe('mw');
  });

  it('sends default numbers as null', () => {
    const input = toInput({ ...emptyForm(), host: 'ha.local' });
    expect(input.port).toBeNull();
    expect(input.interval_seconds).toBeNull();
  });

  it('round-trips a stored view', () => {
    const view = {
      enabled: true, host: 'ha.local', tls: true, port: 8884, username: 'mw',
      password: { is_set: true }, interval_seconds: 10, all_stations: false,
      stations: ['backyard']
    } as Schemas['MqttView'];
    const f = fromView(view);
    expect(f.port).toBe('8884');
    expect(f.password).toBe('');
    expect(f.stations).toEqual(['backyard']);
    expect(toInput(f).port).toBe(8884);
  });

  it('knows the shortest interval', () => {
    expect(intervalProblem('4')).toMatch(/5 seconds/);
    expect(intervalProblem('5')).toBeUndefined();
    expect(intervalProblem('')).toBeUndefined();
  });

  it('maps the light to a tone', () => {
    expect(tone('green')).toBe('success');
    expect(tone('amber')).toBe('warning');
    expect(tone('red')).toBe('danger');
    expect(tone('off')).toBe('neutral');
  });
});
```

- [ ] **Step 2: Run them to see them fail**

Run: `cd ui && pnpm run test -- mqtt`
Expected: fails, because `src/lib/mqtt` is not found.

- [ ] **Step 3: Implement the logic module**

`ui/src/lib/mqtt.ts`:

```ts
import type { Schemas } from '$lib/api/client';

export const DEFAULT_PORT = 1883;
export const DEFAULT_TLS_PORT = 8883;
export const DEFAULT_INTERVAL = 30;
export const MIN_INTERVAL = 5;
export const DEFAULT_STALE_AFTER = 300;

export interface MqttForm {
  enabled: boolean;
  host: string;
  port: string;
  tls: boolean;
  username: string;
  password: string;
  interval: string;
  staleAfter: string;
  allStations: boolean;
  stations: string[];
  topicPrefix: string;
  discoveryPrefix: string;
}

export function emptyForm(): MqttForm {
  return {
    enabled: true,
    host: '',
    port: String(DEFAULT_PORT),
    tls: false,
    username: '',
    password: '',
    interval: String(DEFAULT_INTERVAL),
    staleAfter: String(DEFAULT_STALE_AFTER),
    allStations: true,
    stations: [],
    topicPrefix: '',
    discoveryPrefix: ''
  };
}

export function fromView(view: Schemas['MqttView'] | undefined | null): MqttForm {
  if (!view) return emptyForm();
  return {
    enabled: view.enabled,
    host: view.host,
    port: String(view.port ?? (view.tls ? DEFAULT_TLS_PORT : DEFAULT_PORT)),
    tls: view.tls,
    username: view.username ?? '',
    password: '',
    interval: String(view.interval_seconds ?? DEFAULT_INTERVAL),
    staleAfter: String(view.stale_after_seconds ?? DEFAULT_STALE_AFTER),
    allStations: view.all_stations,
    stations: [...view.stations],
    topicPrefix: view.topic_prefix ?? '',
    discoveryPrefix: view.discovery_prefix ?? ''
  };
}

/** A number, or null when the box is empty or holds the default. */
function numberOrNull(text: string, fallback: number): number | null {
  const t = text.trim();
  if (t === '') return null;
  const n = Number(t);
  return n === fallback ? null : n;
}

function textOrNull(text: string): string | null {
  const t = text.trim();
  return t === '' ? null : t;
}

export function toInput(f: MqttForm): Schemas['MqttInput'] {
  return {
    enabled: f.enabled,
    host: f.host.trim(),
    port: numberOrNull(f.port, f.tls ? DEFAULT_TLS_PORT : DEFAULT_PORT),
    tls: f.tls,
    username: textOrNull(f.username),
    // No response ever returns the stored password, so an empty box means "keep it".
    password: f.password === '' ? null : f.password,
    interval_seconds: numberOrNull(f.interval, DEFAULT_INTERVAL),
    stale_after_seconds: numberOrNull(f.staleAfter, DEFAULT_STALE_AFTER),
    all_stations: f.allStations,
    stations: f.allStations ? [] : f.stations,
    topic_prefix: textOrNull(f.topicPrefix),
    discovery_prefix: textOrNull(f.discoveryPrefix)
  };
}

/** The port to show after the secure-connection switch changes. */
export function portAfterTlsChange(port: string, tls: boolean): string {
  const t = port.trim();
  if (t === '' || t === String(DEFAULT_PORT) || t === String(DEFAULT_TLS_PORT)) {
    return String(tls ? DEFAULT_TLS_PORT : DEFAULT_PORT);
  }
  return t;
}

export function intervalProblem(interval: string): string | undefined {
  const t = interval.trim();
  if (t === '') return undefined;
  const n = Number(t);
  return Number.isFinite(n) && n < MIN_INTERVAL
    ? `The shortest interval is ${MIN_INTERVAL} seconds.`
    : undefined;
}

export type Tone = 'success' | 'warning' | 'danger' | 'neutral';

export function tone(light: string): Tone {
  switch (light) {
    case 'green':
      return 'success';
    case 'amber':
      return 'warning';
    case 'red':
      return 'danger';
    default:
      return 'neutral';
  }
}
```

If the generated `MqttInput` type marks optional fields as `?: … | null` rather than required, `toInput`'s object still type-checks. If `svelte-check` complains, follow what the generated `.d.ts` says.

- [ ] **Step 4: Run the tests to see them pass**

Run: `cd ui && pnpm run test -- mqtt`
Expected: 7 passed.

- [ ] **Step 5: Add the copy**

In `ui/src/lib/copy/share.ts`, add an entry to `destinations` (copy the shape of the forecasts entry):

```ts
  {
    service: 'mqtt',
    label: 'Home Assistant',
    href: '/share/home-assistant',
    summary: 'Show your stations in Home Assistant, through its MQTT broker.'
  },
```

and, next to the other page copy objects in the same file, an `mqtt` section built with the file's own `field({ label, hint })` helper. Every hint must be 90 characters or fewer:

```ts
export const mqtt = {
  back: 'Sharing',
  found: (host: string) => `Found Home Assistant at ${host}.`,
  notFound: 'Home Assistant did not answer on this network. Type its address.',
  test: 'Test',
  testing: 'Testing…',
  passwordStored: 'A password is stored. Leave empty to keep it.',
  stationsSection: 'Stations',
  advancedSection: 'Advanced',
  allStations: 'Send every station',
  fields: {
    enabled: field({ label: 'On', hint: 'Turning this off removes the stations from Home Assistant.' }),
    host: field({ label: 'Broker address', hint: 'Usually homeassistant.local, where the Mosquitto add-on runs.' }),
    port: field({ label: 'Port', hint: '1883, or 8883 with a secure connection.' }),
    tls: field({ label: 'Secure connection', hint: 'Only if your broker has a certificate from a public authority.' }),
    username: field({ label: 'Username', hint: 'The Home Assistant user you made for ModernWeather.' }),
    password: field({ label: 'Password', hint: "That user's password." }),
    interval: field({ label: 'Send every (seconds)', hint: 'How often Home Assistant gets new readings. At least 5.' }),
    staleAfter: field({ label: 'Unavailable after (seconds)', hint: 'A station silent this long shows as unavailable.' }),
    topicPrefix: field({ label: 'Topic prefix', hint: 'Change only if two ModernWeather servers share one broker.' }),
    discoveryPrefix: field({ label: 'Discovery prefix', hint: "Home Assistant's MQTT discovery prefix. Usually homeassistant." })
  }
};
```

Export `mqtt` from `ui/src/lib/copy/index.ts` the way `share` is exported, if the index re-exports by name.

- [ ] **Step 6: Expose the view and register the page**

In `ui/src/lib/live/config.svelte.ts`, next to the `forecasts` getter, add:

```ts
  get mqtt() {
    return this.value?.mqtt;
  }
```

In `ui/src/lib/pages.ts` (lines 33–41), add the `/share/home-assistant` route in the same form as `/share/forecasts`.

In `ui/src/routes/share/+page.svelte`, in `componentFor(service)`, map `'mqtt'` to the `mqtt:publish` component (prefix `mqtt:`).

- [ ] **Step 7: Build the page**

`ui/src/routes/share/home-assistant/+page.svelte`:

```svelte
<script lang="ts">
  import FailureNotice from '$lib/components/FailureNotice.svelte';
  import { api, asFailure, unwrap, type ApiFailure, type Schemas } from '$lib/api/client';
  import { common, destinations, mqtt as copy } from '$lib/copy';
  import { Field, Notice, PageHeader, Section, Status, Switch, toast } from '$lib/ui';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import {
    emptyForm, fromView, intervalProblem, portAfterTlsChange, toInput, tone, type MqttForm
  } from '$lib/mqtt';

  const d = destinations.find((x) => x.service === 'mqtt')!;

  let form = $state<MqttForm>(emptyForm());
  let loadedFor = $state<number | null>(null);
  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let preview = $state<string | null>(null);
  let found = $state<string | null>(null);
  let testing = $state(false);
  let tested = $state<Schemas['MqttTestResult'] | null>(null);
  let light = $state<Schemas['MqttStatusView'] | null>(null);

  $effect(() => {
    if (!config.value) void config.load();
  });

  // Fill the form when the configuration arrives, not on every render, so typing is kept.
  $effect(() => {
    if (!config.value || loadedFor === config.generation) return;
    form = fromView(config.mqtt);
    loadedFor = config.generation;
    if (!config.mqtt) void findHomeAssistant();
  });

  // The light, every five seconds while the page is open.
  $effect(() => {
    const refresh = async () => {
      try {
        light = unwrap(await api.GET('/api/v1/mqtt/status'));
      } catch {
        light = null;
      }
    };
    void refresh();
    const timer = setInterval(refresh, 5000);
    return () => clearInterval(timer);
  });

  async function findHomeAssistant() {
    try {
      const answer = unwrap(await api.GET('/api/v1/mqtt/find-home-assistant'));
      if (answer.host && form.host === '') {
        form.host = answer.host;
        found = answer.host;
      }
    } catch {
      // Not finding it is normal under Docker; the hint says what to type.
    }
  }

  async function test() {
    testing = true;
    tested = null;
    try {
      tested = unwrap(await api.POST('/api/v1/mqtt/test', { body: toInput(form) }));
    } catch (e) {
      failure = asFailure(e);
    } finally {
      testing = false;
    }
  }

  async function propose(e?: SubmitEvent) {
    e?.preventDefault();
    failure = null;
    preview = null;
    try {
      preview = previewSentence(await previewChange({ change: 'put_mqtt', mqtt: toInput(form) }));
    } catch (err) {
      failure = asFailure(err);
    }
  }

  async function save() {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(await api.PUT('/api/v1/mqtt', { body: toInput(form) }));
      saves.accept(applied);
      await config.refresh();
      preview = null;
      toast('Saved.', 'success');
    } catch (err) {
      failure = asFailure(err);
    } finally {
      busy = false;
    }
  }

  function toggleStation(key: string, on: boolean) {
    form.stations = on ? [...form.stations, key] : form.stations.filter((k) => k !== key);
  }

  const err = (path: string) => failure?.fields.get(path);
</script>

<svelte:head><title>{d.label} · ModernWeather</title></svelte:head>

<PageHeader title={d.label} description={d.summary} back={{ href: '/share', label: copy.back }}>
  {#snippet status()}
    {#if light}
      <Status tone={tone(light.light)} label={light.light === 'off' ? common.off : light.sentence} />
    {/if}
  {/snippet}
</PageHeader>

{#if light && light.light !== 'off'}
  <Notice tone={tone(light.light) === 'success' ? 'neutral' : tone(light.light)} role="status">
    {light.sentence}
  </Notice>
{/if}

<form class="form" onsubmit={propose} novalidate>
  <Section title={d.label}>
    <div class="fields">
      <Field copy={copy.fields.enabled}>
        {#snippet children({ id, describedBy })}
          <Switch {id} {describedBy} checked={form.enabled} onchange={(next) => (form.enabled = next)} />
        {/snippet}
      </Field>

      <Field copy={copy.fields.host} note={found ? copy.found(found) : undefined} error={err('host')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-md" bind:value={form.host} placeholder="homeassistant.local"
            aria-describedby={describedBy} aria-invalid={invalid} autocomplete="off" />
        {/snippet}
      </Field>

      <Field copy={copy.fields.tls}>
        {#snippet children({ id, describedBy })}
          <Switch {id} {describedBy} checked={form.tls}
            onchange={(next) => { form.tls = next; form.port = portAfterTlsChange(form.port, next); }} />
        {/snippet}
      </Field>

      <Field copy={copy.fields.port} error={err('port')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-xs" type="number" min="1" max="65535" bind:value={form.port}
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>

      <Field copy={copy.fields.username} error={err('username')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-md" bind:value={form.username} autocomplete="off"
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>

      <Field copy={copy.fields.password}
        note={config.mqtt?.password.is_set ? copy.passwordStored : undefined} error={err('password')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-md" type="password" bind:value={form.password} autocomplete="off"
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>

      <div class="actions">
        <button type="button" class="btn btn-sm" onclick={test} disabled={testing || form.host.trim() === ''}>
          {copy.test}
        </button>
        {#if testing}
          <Status tone="info" label={copy.testing} busy />
        {:else if tested}
          <Status tone={tested.ok ? 'success' : 'danger'} label={tested.sentence} />
        {/if}
      </div>

      <Field copy={copy.fields.interval} error={err('interval_seconds') ?? intervalProblem(form.interval)}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-xs" type="number" min="5" bind:value={form.interval}
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>
    </div>
  </Section>

  <Section title={copy.stationsSection}>
    <label class="check">
      <input type="checkbox" bind:checked={form.allStations} /> {copy.allStations}
    </label>
    {#if !form.allStations}
      {#each config.stations as station (station.key)}
        <label class="check">
          <input type="checkbox" checked={form.stations.includes(station.key)}
            onchange={(e) => toggleStation(station.key, e.currentTarget.checked)} />
          {station.name}
        </label>
      {/each}
      {#if err('stations')}<p class="error" role="alert">{err('stations')}</p>{/if}
    {/if}
  </Section>

  <Section title={copy.advancedSection}>
    <div class="fields">
      <Field copy={copy.fields.staleAfter} error={err('stale_after_seconds')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-xs" type="number" min="1" bind:value={form.staleAfter}
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>
      <Field copy={copy.fields.topicPrefix} error={err('topic_prefix')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-sm" bind:value={form.topicPrefix} placeholder="modernweather"
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>
      <Field copy={copy.fields.discoveryPrefix} error={err('discovery_prefix')}>
        {#snippet children({ id, describedBy, invalid })}
          <input {id} class="w-sm" bind:value={form.discoveryPrefix} placeholder="homeassistant"
            aria-describedby={describedBy} aria-invalid={invalid} />
        {/snippet}
      </Field>
    </div>
  </Section>

  {#if failure}
    <FailureNotice {failure} shown={['host', 'port', 'username', 'password', 'interval_seconds',
      'stale_after_seconds', 'topic_prefix', 'discovery_prefix', 'stations']} />
  {/if}

  {#if preview}
    <Notice tone="neutral" role="status">
      {preview}
      {#snippet actions()}
        <div class="actions">
          <button type="button" class="btn btn-primary" onclick={save} disabled={busy}>
            {busy ? common.saving : common.save}
          </button>
          <button type="button" class="btn" onclick={() => (preview = null)}>{common.cancel}</button>
        </div>
      {/snippet}
    </Notice>
  {:else}
    <div class="actions">
      <button type="submit" class="btn btn-primary" disabled={busy}>{common.save}</button>
    </div>
  {/if}
</form>

<style>
  .fields { display: flex; flex-direction: column; gap: var(--space-5); }
  .check { display: flex; gap: var(--space-2); align-items: center; margin-bottom: var(--space-2); }
  .error { color: var(--bad); font-size: var(--text-sm); }
</style>
```

The state variable is `light`, not `status`, so it does not shadow `PageHeader`'s `status` snippet (the name `UploadServiceForm.svelte` uses). Check that `Notice` accepts `tone="warning"` and `"danger"`; it does in `src/lib/ui/Notice.svelte` if `UploadServiceForm` is any guide.

- [ ] **Step 8: Check, lint, test, build**

Run: `cd ui && pnpm run check && pnpm run lint && pnpm run test && pnpm run build`
Expected: all pass.

Run: `cargo xtask gate ui-copy && cargo xtask gate ui-bundle`
Expected: both pass. A hint over 90 characters fails `ui-copy`; shorten it.

- [ ] **Step 9: Commit**

```bash
git add ui
git commit -m "feat(ui): Home Assistant page"
```

---

### Task 20: The owner's guide

**Files:**
- Create: `docs/connect-home-assistant.md`
- Modify: `INSTALL.md` (add a link)
- Modify: `docs/service-architecture.md` §9.2 (point at the real files)

- [ ] **Step 1: Write the guide**

`docs/connect-home-assistant.md`:

````markdown
# Showing your weather station in Home Assistant

ModernWeather can send your station's readings to Home Assistant. Your station shows up as a
device, with a sensor for each thing it measures: temperature, humidity, wind, rain and the
rest. Home Assistant needs no YAML. You set this up once on ModernWeather's Sharing page.

## What you need

- Home Assistant, on the same network as ModernWeather.
- The **Mosquitto broker** add-on in Home Assistant. This is the message service the two use
  to talk.

## Steps

### 1. Install the Mosquitto broker

In Home Assistant, open **Settings → Add-ons → Add-on Store**, find **Mosquitto broker**,
and click **Install**, then **Start**. Home Assistant offers to set up the **MQTT**
integration. Accept it.

### 2. Make a Home Assistant user for ModernWeather

Open **Settings → People → Users** and click **Add user**. Name it `modernweather`, pick a
password, and turn off **Can only log in from the local network** if it is on. Mosquitto
accepts any Home Assistant user, so this is the username and password ModernWeather will use.

### 3. Fill in ModernWeather's Home Assistant page

In ModernWeather's management page, open **Sharing → Home Assistant**.

- **Broker address** is filled in for you if ModernWeather found Home Assistant on your
  network ("Found Home Assistant at …"). If it is empty, type `homeassistant.local`, or Home
  Assistant's IP address.
- Enter the **username** and **password** from step 2.
- Click **Test**. It should say **Connected.**
- Click **Save**, then confirm.

### 4. Find your station in Home Assistant

Open **Settings → Devices & services → MQTT**. Your station is listed as a device under its
name, within a minute. Click it to see its sensors.

## Check that it worked

The Home Assistant page in ModernWeather shows a green light and "Connected, last sent … ago".
In Home Assistant, the sensors change every 30 seconds.

## Troubleshooting

**"Can't reach homeassistant.local, retrying"** (amber, then red after ten minutes).
ModernWeather cannot find the broker. Check that the Mosquitto add-on is running. If
ModernWeather runs in Docker, `homeassistant.local` may not work from inside the container:
use Home Assistant's IP address instead.

**"Broker rejected the username or password"** (red). Check the user from step 2 and type the
password again. After you fix it in Home Assistant, ModernWeather tries again within five
minutes. You don't need to change anything in ModernWeather.

**"The secure connection … failed"**. Turn off **Secure connection** and use port 1883. The
Mosquitto add-on does not use a secure connection unless you set one up, and ModernWeather
only accepts certificates from a public authority.

**A station shows "Unavailable".** ModernWeather has had no reading from it for five minutes.
Check the station on ModernWeather's Stations page.

**Two ModernWeather servers on one Home Assistant.** Give each one a different **Discovery
prefix** and **Topic prefix** under **Advanced**, or each will remove the other's stations.

## Turning it off

Switch **On** off and save. ModernWeather removes its stations from Home Assistant.
````

- [ ] **Step 2: Link it**

In `INSTALL.md`, after the list of install guides, add:

```markdown
After installing, to see your station in Home Assistant, see
[docs/connect-home-assistant.md](docs/connect-home-assistant.md).
```

- [ ] **Step 3: Correct §9.2**

In `docs/service-architecture.md` §9.2, add below its table:

```markdown
**As built** (docs/reconciliation.md A-MQTT-1): the MQTT publisher is `mw_output::mqtt`, as
three components (`mqtt:fold`, the `OnReading { All, Lossy, 5s }` arm above; `mqtt:publish`,
a `Service` owning the connection; `mqtt:retire`, while switched off). It is there because only
`mw-output` may hold a TLS trust store, and because an `OnReading` body cannot keep a
connection or a timer.
```

- [ ] **Step 4: Commit**

```bash
git add docs/connect-home-assistant.md INSTALL.md docs/service-architecture.md
git commit -m "docs: connect ModernWeather to Home Assistant"
```

---

### Task 21: Full verification

- [ ] **Step 1: Run the PR gate locally**

```bash
cargo fmt --all --check
PATH=~/.rustup/toolchains/1.96.0-aarch64-apple-darwin/bin:$PATH cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo xtask gate layout
cargo xtask gate codegen-drift
cargo xtask gate legacy-import-drift
cargo xtask gate mgmt-schema-drift
cargo xtask gate ui-bundle
cargo xtask gate ui-copy
(cd ui && pnpm install --frozen-lockfile && pnpm run check && pnpm run lint && pnpm run test && pnpm run build)
ci/mqtt/run-tests.sh
git status --short
```

Expected: every command succeeds and `git status` shows nothing. On macOS, `mw-station`'s pty tests fail by design (they are Linux-only), and `tests/auth.rs` `first_run_prints…` is flaky. Any other failure is real: find the cause, and do not skip or disable the test.

- [ ] **Step 2: Manual check, for the owner to run**

These commands are for the owner. They start Home Assistant and Mosquitto in Docker. Home Assistant's container image is about 2 GB; check `docker system df` first, because the Docker VM's disk is small.

```bash
mkdir -p scratch/ha/config scratch/ha/mosquitto
cat > scratch/ha/mosquitto/mosquitto.conf <<'EOF'
listener 1883
allow_anonymous false
password_file /mosquitto/config/passwd
EOF
docker run --rm -v "$PWD/scratch/ha/mosquitto:/work" eclipse-mosquitto:2 \
  mosquitto_passwd -b -c /work/passwd modernweather test-password
docker network create mw-ha
docker run -d --name mw-ha-mosquitto --network mw-ha -p 1883:1883 \
  -v "$PWD/scratch/ha/mosquitto/mosquitto.conf:/mosquitto/config/mosquitto.conf:ro" \
  -v "$PWD/scratch/ha/mosquitto/passwd:/mosquitto/config/passwd:ro" eclipse-mosquitto:2
docker run -d --name mw-ha --network mw-ha -p 8123:8123 \
  -v "$PWD/scratch/ha/config:/config" ghcr.io/home-assistant/home-assistant:stable
```

Then:
1. Open <http://localhost:8123>, create the owner account, and add the **MQTT** integration with broker `mw-ha-mosquitto`, port 1883, user `modernweather`, password `test-password`.
2. Run a ModernWeather with a station (the dev setup you normally use). On its **Sharing → Home Assistant** page enter `127.0.0.1`, port 1883, `modernweather` / `test-password`. Press **Test** and expect "Connected."; then save.
3. In Home Assistant, **Settings → Devices & services → MQTT** lists the station with its sensors. Temperature shows in your Home Assistant unit system. Change **Settings → System → General → Unit system** to Metric, and expect °C and mm.
4. Stop ModernWeather. Within a minute every sensor shows **Unavailable**.
5. Start it again. Switch **On** off on the page and save. The device disappears from Home Assistant.

Clean up: `docker rm -f mw-ha mw-ha-mosquitto && docker network rm mw-ha`. Remove images by name only if you want the space back (`docker rmi ghcr.io/home-assistant/home-assistant:stable eclipse-mosquitto:2`); never `docker image prune -a`.

- [ ] **Step 3: Push and open the PR**

Only when the owner asks. The PR description lists "Where this plan departs from the spec", items 1–13, and the `/latest` `dayrain` observation from item 6.
