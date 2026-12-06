-- When each station's alerts were last fetched successfully, for the public weather page.
--
-- `AlertStore::store_alerts` revises and never deletes, so an alert the issuing office
-- cancels early stays in `alerts` until its original expiry. `/api/alerts` must not show a
-- cancelled warning, so it shows an alert only if the station's most recent successful
-- fetch contained it: `alerts.updated_at >= alert_fetches.fetched_at`. Both are written in
-- one transaction, where `now()` is the same instant, and an empty fetch still moves
-- `fetched_at` -- an empty list is how a cancellation arrives. A failed fetch never reaches
-- the store, so it leaves the last known set up until each alert's own expiry.
CREATE TABLE alert_fetches (
    station_id text        PRIMARY KEY REFERENCES stations (station_id) ON DELETE CASCADE,
    fetched_at timestamptz NOT NULL
);

COMMENT ON TABLE alert_fetches IS
    'The last successful aeris:alerts fetch per station. /api/alerts shows only the alerts '
    'that fetch contained (alerts.updated_at >= fetched_at).';
