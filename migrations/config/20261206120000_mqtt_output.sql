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
