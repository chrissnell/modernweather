-- The counted snowfall `snow:depth` derives, and how far it has derived.
--
-- Every snowfall total `/snow` serves is a sum over `snow_increments`. Rows newer than a
-- day are re-derived as hindsight arrives (a dip is only known to be a dip once the depth
-- has come back); older rows are final.

CREATE TABLE snow_increments (
    station_id text        NOT NULL REFERENCES stations (station_id) ON DELETE CASCADE,
    -- The bucket in which the rise was counted.
    at         timestamptz NOT NULL,
    -- Millimetres, like every snow quantity below the serving layer.
    amount_mm  real        NOT NULL CHECK (amount_mm > 0),
    PRIMARY KEY (station_id, at)
);

-- Not a hypertable: a snowy season is a few thousand rows per gauge.

CREATE TABLE snow_increment_progress (
    station_id      text        PRIMARY KEY REFERENCES stations (station_id) ON DELETE CASCADE,
    -- Increments are final before this instant less a day. Absent for a gauge that has
    -- never been derived, which is what triggers the whole-season pass.
    derived_through timestamptz NOT NULL
);
