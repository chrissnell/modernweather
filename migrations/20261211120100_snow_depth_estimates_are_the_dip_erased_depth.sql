-- `snow_depth_estimates` now holds the snow depth with the gauge's dips erased, written by
-- `snow:depth` in the same pass that counts the snowfall. `snow:smoothing`, which wrote a
-- quantile-smoothed, rate-limited series here, is gone.

COMMENT ON TABLE snow_depth_estimates IS
    'Snow depth in INCHES per bucket with dips erased, written by snow:depth; the series '
    'the snowfall totals are counted from and the chart''s estimated line.';

COMMENT ON COLUMN snow_depth_estimates.depth_in IS
    'Inches. The stored depth after any drop that recovers within eight hours has been '
    'filled to the level before it. /span serves it as a snow gauge''s extrafloat1.';

-- The rows already here are the old smoothing, and a derivation replaces only what is
-- after its checkpoint. Clearing the progress with them makes the first tick after this
-- derive the whole season, so the estimates and the counted snowfall come from one pass.
DELETE FROM snow_depth_estimates;
DELETE FROM snow_increment_progress;
DELETE FROM snow_increments;
