-- Data API v2: a unit preference per website, and station ids that are never reused.
--
-- The ADD COLUMNs come first on purpose: they fail when the file is applied twice, so a
-- second application stops before the rebuild (ci/db/migrate-twice.sh).
--
-- The unit codes are mw_types::units' (generated/rust/units.rs, QUANTITIES). NULL means
-- "whatever the preset says".

ALTER TABLE website ADD COLUMN unit_preset TEXT NOT NULL DEFAULT 'us'
    CHECK (unit_preset IN ('us', 'metric', 'uk', 'canada', 'metric_ms'));
ALTER TABLE website ADD COLUMN unit_temperature TEXT
    CHECK (unit_temperature IS NULL OR unit_temperature IN ('degF', 'degC'));
ALTER TABLE website ADD COLUMN unit_speed TEXT
    CHECK (unit_speed IS NULL OR unit_speed IN ('mph', 'km/h', 'm/s', 'kn'));
ALTER TABLE website ADD COLUMN unit_pressure TEXT
    CHECK (unit_pressure IS NULL OR unit_pressure IN ('inHg', 'hPa', 'kPa', 'mmHg'));
ALTER TABLE website ADD COLUMN unit_rain TEXT
    CHECK (unit_rain IS NULL OR unit_rain IN ('in', 'mm'));
ALTER TABLE website ADD COLUMN unit_snow TEXT
    CHECK (unit_snow IS NULL OR unit_snow IN ('in', 'cm', 'mm'));
ALTER TABLE website ADD COLUMN unit_distance TEXT
    CHECK (unit_distance IS NULL OR unit_distance IN ('mi', 'km'));

-- `stations` is rebuilt with AUTOINCREMENT, so a deleted station's id is never handed to a
-- new one: v2 clients may hold ids. The copy sets sqlite_sequence to the highest id today;
-- ids above it that were deleted earlier are not recorded anywhere and stay unprotected.
--
-- sqlx runs every SQLite migration in a transaction (sqlx-sqlite 0.8 ignores
-- `-- no-transaction`), where `PRAGMA foreign_keys = OFF` does nothing. So the old table
-- is dropped with keys on: that cascades into station_service and mqtt_station and nulls
-- the website's station keys, and a website with snow or air quality on would then fail
-- its own CHECK. The rows are saved first, the features switched off for the drop, and
-- everything put back once `stations` exists again under its name.

CREATE TABLE stations_new (
    -- The surrogate integer the FROZEN contract returns. `/stationinfo` emits
    -- `stations[].id` as an integer (contract/fixtures/stationinfo-full.json: `{"id":4,
    -- "name":"aqmon",...}`) and W3 §7's config payload emits `stationID` and
    -- `airQualityDeviceID` as integers. `station_key` is the domain identity and is unique,
    -- but it is text, so it cannot be the source of those three frozen fields -- which is
    -- why the Go `devices.id` surrogate is carried forward rather than dropped.
    id                          INTEGER PRIMARY KEY AUTOINCREMENT,
    station_key                 TEXT NOT NULL UNIQUE,
    -- The node that measures this station. Equal to `node.node_id` for a local station;
    -- a peer's `node_id` for one that arrived by registration, which is what makes
    -- W5 §0.6's read-only "Received from {peer}" entry a query rather than a flag.
    -- Deliberately NOT a foreign key to `peers`: a station may be two hops away, so its
    -- owning node is not necessarily a node this one has a peer row for (W7 §8.4's relay,
    -- and W7 D-36's default that stops it being the common case).
    owning_node_id              BLOB NOT NULL CHECK (length(owning_node_id) = 16),
    name                        TEXT NOT NULL,
    -- The CONFIGURED device type, which is the vocabulary `/stationinfo` returns --
    -- `campbellscientific`, not `campbell`. docs/legacy-api-contract.md §3.1 is explicit
    -- that this and `/latest`'s driver-self-reported `stationtype` "are not the same set
    -- and must not be unified": for Campbell the configured type is `campbellscientific`
    -- and the driver name is `campbell`. Five frozen fixtures carry the configured form.
    -- The permitted set is constrained below, for local stations only.
    type                        TEXT NOT NULL,
    -- W5 §1.2's "Collecting readings" toggle. Under W2a §2.5 this produces a plan diff
    -- that stops the station component; today it writes the column and nothing stops,
    -- because `ReloadControllersConfig` never compares contents.
    enabled                     INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),

    latitude                    REAL CHECK (latitude IS NULL OR latitude BETWEEN -90 AND 90),
    longitude                   REAL CHECK (longitude IS NULL OR longitude BETWEEN -180 AND 180),
    altitude_m                  REAL,
    -- IANA name (W2a D-11). A station with a `Calendar` component and no valid zone is a
    -- plan error rather than a silent fallback to UTC, which is what the Go rollovers do
    -- today -- `date_trunc('day', NOW())` truncates in the database server's zone and the
    -- device's declared `timezone` is used nowhere but rendering sun times.
    timezone                    TEXT,
    -- Public identity, printed on every packet. Not a credential, and not the APRS-IS
    -- passcode, which is on the `uploader` row (W7 §6.2).
    wind_dir_correction_degrees INTEGER NOT NULL DEFAULT 0
                                    CHECK (wind_dir_correction_degrees BETWEEN -360 AND 360),
    snow_base_distance_mm       REAL CHECK (snow_base_distance_mm IS NULL
                                            OR snow_base_distance_mm > 0),

    -- `StationIdentity` (W2a §4a.4).
    identity_kind               TEXT NOT NULL CHECK (identity_kind IN (
                                    'fixed', 'from_path', 'from_query', 'from_payload',
                                    'from_registration')),
    -- Ambient sends `?ID=` and `?PASSWORD=` in one request. The secret is compared in
    -- constant time against the registry (D-33); today any request arriving on the port is
    -- trusted as that station.
    ingest_secret_hash          TEXT,

    -- `Transport` (W2a §4a.3), as a tagged union over one row. A transport is 1:1 with the
    -- station it configures -- it IS the station's hardware -- so sparse columns are the
    -- right shape here, which is exactly what they are not for services (D-66).
    -- NULL for a station received from a peer: that station is inventory on this node, not
    -- a component, and its transport is configured on the node that owns it.
    -- W2a §4a.3's `Transport`, minus `GrpcIn`. The one driver that used `GrpcIn` is the
    -- gRPC receiver, which is an `ingest` row here (see the comment above on
    -- `from_registration`) -- so listing it would admit a combination no driver has while
    -- the combination §4a.5 DOES have, `GrpcIn` + `FromRegistration`, is rejected by the
    -- transport/identity CHECK below. Removing it is what makes the two agree.
    transport_kind              TEXT CHECK (transport_kind IS NULL OR transport_kind IN (
                                    'serial', 'tcp_out', 'http_out', 'grpc_out', 'mqtt_sub',
                                    'http_in', 'udp_in')),
    transport_dev               TEXT,
    transport_baud              INTEGER CHECK (transport_baud IS NULL OR transport_baud > 0),
    transport_host              TEXT,
    transport_port              INTEGER CHECK (transport_port IS NULL
                                               OR transport_port BETWEEN 1 AND 65535),
    transport_url               TEXT,
    transport_method            TEXT,
    -- `HttpOut { auth: Option<SecretString> }` (W2a §4a.3), for §4a.7's vendor-cloud poll.
    transport_auth              TEXT,
    -- `GrpcOut { streaming: bool }` (W2a §4a.3). Load-bearing rather than descriptive: it
    -- is what §4a.3's trigger-implication table reads to decide `Service` against `Every`,
    -- and that implication "is checked at plan time", so M2-3 has to be able to see it.
    transport_streaming         INTEGER CHECK (transport_streaming IS NULL
                                               OR transport_streaming IN (0, 1)),
    transport_mount             TEXT,
    transport_group             TEXT,
    transport_topic             TEXT,
    transport_tls_ca_path       TEXT,
    transport_tls_cert_path     TEXT,
    transport_tls_key_path      TEXT,

    registered_at               INTEGER NOT NULL DEFAULT (unixepoch()),
    last_seen                   INTEGER,
    created_at                  INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at                  INTEGER NOT NULL DEFAULT (unixepoch()), presented_key TEXT CHECK (
    CASE identity_kind
        WHEN 'fixed'             THEN presented_key IS NULL
        WHEN 'from_registration' THEN presented_key IS NULL
        ELSE presented_key IS NULL OR presented_key <> ''
    END
), wll_sensor_mapping TEXT CHECK (
    wll_sensor_mapping IS NULL OR wll_sensor_mapping <> ''
), wll_poll_interval_seconds INTEGER CHECK (
    wll_poll_interval_seconds IS NULL OR wll_poll_interval_seconds >= 30
), snow_season_adjustment_mm REAL
    CHECK (snow_season_adjustment_mm IS NULL OR snow_season_adjustment_mm > 0), snow_season_adjustment_set_at INTEGER, snow_reference_temp_station TEXT, snow_reference_temp_metric TEXT,

    -- A station has a local transport if and only if it was not received by registration.
    CHECK ((transport_kind IS NULL) = (identity_kind = 'from_registration')),

    -- The configured device types, in the spelling the frozen contract uses -- Go's
    -- `validTypes` (pkg/config/provider.go:449) plus `weatherlink-live`, minus
    -- `grpcreceiver`, which is an `ingest` row here and never a local transport. NOT the
    -- driver names: `campbellscientific` and `ambient-customized` are what
    -- docs/legacy-api-contract.md §3.1 freezes, and writing `campbell`/`ambient` here would
    -- make M7-4's configuration migration either impossible or a silent contract break.
    --
    -- Local stations only. A station received by registration carries the SATELLITE's
    -- `station_type`, and a newer peer with a driver this collector has never heard of must
    -- not fail to enrol against an older collector: W7 §5.2 puts `software` on the peer row
    -- precisely because version skew between nodes is expected. `/stationinfo` can still
    -- emit `grpcreceiver` for such a row, which is the seventh name in §3.1's list.
    CHECK (transport_kind IS NULL OR type IN (
               'campbellscientific', 'davis', 'snowgauge', 'ambient-customized',
               'airgradient', 'weatherlink-live')),

    -- W2a §4a.4, the invariant MQTT broke and the one that makes the Ambient bug
    -- unrepresentable: cardinality is One if and only if identity is Fixed, and connection
    -- direction only sets the DEFAULT identity strategy. An inbound transport therefore
    -- cannot be `fixed` -- that is the bug, where the port a request arrived on was the
    -- station's identity. Checked here as well as at plan time because a schema that can
    -- hold the state means every reader has to handle it.
    CHECK (identity_kind <> 'fixed'
           OR transport_kind NOT IN ('http_in', 'udp_in', 'grpc_in')),

    -- Each transport variant's required fields. Without these, "a serial station with no
    -- device path" is a row rather than a rejection.
    CHECK (transport_kind <> 'serial'
           OR (transport_dev IS NOT NULL AND transport_baud IS NOT NULL)),
    CHECK (transport_kind <> 'tcp_out'
           OR (transport_host IS NOT NULL AND transport_port IS NOT NULL)),
    CHECK (transport_kind <> 'http_out' OR transport_url IS NOT NULL),
    CHECK (transport_kind <> 'grpc_out'
           OR (transport_url IS NOT NULL AND transport_streaming IS NOT NULL)),
    -- COALESCE for the same reason: `transport_kind` is NULL on a received station, and
    -- `NULL = 'grpc_out'` is NULL, so these two would admit a received station carrying a
    -- streaming flag or a credential for a transport it does not have.
    CHECK (transport_streaming IS NULL OR COALESCE(transport_kind, '') = 'grpc_out'),
    CHECK (transport_auth IS NULL OR COALESCE(transport_kind, '') = 'http_out'),
    CHECK (transport_kind <> 'mqtt_sub'
           OR (transport_url IS NOT NULL AND transport_topic IS NOT NULL)),
    CHECK (transport_kind <> 'http_in' OR transport_mount IS NOT NULL),
    CHECK (transport_kind <> 'udp_in' OR transport_port IS NOT NULL),
    -- A certificate without its key, again.
    CHECK ((transport_tls_cert_path IS NULL) = (transport_tls_key_path IS NULL))
) STRICT;

INSERT INTO stations_new (
    id, station_key, owning_node_id, name, type, enabled, latitude, longitude,
    altitude_m, timezone, wind_dir_correction_degrees, snow_base_distance_mm,
    identity_kind, ingest_secret_hash, transport_kind, transport_dev, transport_baud,
    transport_host, transport_port, transport_url, transport_method, transport_auth,
    transport_streaming, transport_mount, transport_group, transport_topic,
    transport_tls_ca_path, transport_tls_cert_path, transport_tls_key_path,
    registered_at, last_seen, created_at, updated_at, presented_key, wll_sensor_mapping,
    wll_poll_interval_seconds, snow_season_adjustment_mm, snow_season_adjustment_set_at,
    snow_reference_temp_station, snow_reference_temp_metric
)
SELECT
    id, station_key, owning_node_id, name, type, enabled, latitude, longitude,
    altitude_m, timezone, wind_dir_correction_degrees, snow_base_distance_mm,
    identity_kind, ingest_secret_hash, transport_kind, transport_dev, transport_baud,
    transport_host, transport_port, transport_url, transport_method, transport_auth,
    transport_streaming, transport_mount, transport_group, transport_topic,
    transport_tls_ca_path, transport_tls_cert_path, transport_tls_key_path,
    registered_at, last_seen, created_at, updated_at, presented_key, wll_sensor_mapping,
    wll_poll_interval_seconds, snow_season_adjustment_mm, snow_season_adjustment_set_at,
    snow_reference_temp_station, snow_reference_temp_metric
FROM stations;

CREATE TEMP TABLE keep_station_service AS SELECT * FROM station_service;
CREATE TEMP TABLE keep_mqtt_station AS SELECT * FROM mqtt_station;
CREATE TEMP TABLE keep_website AS
    SELECT id, primary_station_key, snow_enabled, snow_station_key,
           air_quality_enabled, air_quality_station_key
      FROM website;
UPDATE website SET snow_enabled = 0, air_quality_enabled = 0;

DROP TABLE stations;
ALTER TABLE stations_new RENAME TO stations;
CREATE INDEX stations_owning_node_id ON stations (owning_node_id);
CREATE UNIQUE INDEX stations_name ON stations (name);
CREATE UNIQUE INDEX stations_presented_key ON stations (lower(presented_key))
    WHERE presented_key IS NOT NULL;

INSERT INTO station_service SELECT * FROM keep_station_service;
INSERT INTO mqtt_station SELECT * FROM keep_mqtt_station;
UPDATE website
   SET primary_station_key     = k.primary_station_key,
       snow_enabled            = k.snow_enabled,
       snow_station_key        = k.snow_station_key,
       air_quality_enabled     = k.air_quality_enabled,
       air_quality_station_key = k.air_quality_station_key
  FROM keep_website AS k
 WHERE website.id = k.id;

DROP TABLE keep_station_service;
DROP TABLE keep_mqtt_station;
DROP TABLE keep_website;
