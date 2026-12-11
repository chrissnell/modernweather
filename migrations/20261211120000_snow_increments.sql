-- The counted snowfall `snow:depth` derives, and where its walk has got to.
--
-- Every snowfall total `/snow` serves is a sum over `snow_increments`. The rows are the
-- output of one continuous walk over the gauge's depth, resumed on each pass from the
-- checkpoint in `snow_increment_progress`. Rows after the checkpoint are re-derived as
-- hindsight arrives (a dip is only known to be a dip once the depth has come back); rows at
-- or before it are final.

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
    station_id    text             PRIMARY KEY REFERENCES stations (station_id) ON DELETE CASCADE,
    -- Increments at or before this instant are final. It trails the present by a day,
    -- which is more than the sixteen hours of hindsight a dip needs. No row for a gauge
    -- that has never been derived, which is what starts the walk at the season's start.
    checkpoint_at timestamptz      NOT NULL,
    -- The walk's state after the last depth at or before `checkpoint_at`, so the next pass
    -- resumes the same walk: the level the next rise is measured from, the last depth
    -- seen (both NULL before any depth), and whether a rise was being counted.
    baseline_mm   double precision,
    previous_mm   double precision,
    counting      boolean          NOT NULL DEFAULT false
);
