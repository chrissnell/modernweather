-- `stations.aprs_callsign` moved to the station's `aprs` pairing
-- (`station_service.remote_station_id`) in 20261205120000. Nothing reads it now.
-- It is in no CHECK, index, view or trigger, so SQLite allows a plain drop.
ALTER TABLE stations DROP COLUMN aprs_callsign;
