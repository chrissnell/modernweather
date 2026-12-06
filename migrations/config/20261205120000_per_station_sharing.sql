-- Per-station sharing.
--
-- One sharing account (`uploader`) can now send several stations, so the values that
-- differ per station move onto the pairing:
--
--   * `remote_station_key` -- the Weather Underground / PWS Weather key. Both services
--     issue it per station, so an account shared by two stations needs two keys. A
--     secret: the API never returns it.
--   * the APRS call sign -- into `remote_station_id`, the column WU/PWS already use for
--     their Station ID. `stations.aprs_callsign` is dropped by the next migration, once
--     nothing reads it.
--
-- `uploader.api_key` and `uploader.aprs_passcode` are cleared and no longer read, but
-- not dropped: both appear in `uploader` CHECKs, so dropping them means rebuilding the
-- table, and `DROP TABLE uploader` cascades into `station_service`. Migrations run in a
-- transaction, where `PRAGMA foreign_keys = OFF` has no effect. The passcode is always
-- worked out from the call sign, so a stored one can only be wrong.

ALTER TABLE station_service ADD COLUMN remote_station_key TEXT;

-- At most one pairing per account exists today (the old one-station rule), so this
-- copies each key to exactly one place.
UPDATE station_service
   SET remote_station_key = (SELECT u.api_key FROM uploader u WHERE u.id = station_service.uploader_id)
 WHERE service IN ('wunderground', 'pwsweather');

UPDATE station_service
   SET remote_station_id = COALESCE(
         (SELECT NULLIF(trim(s.aprs_callsign), '')
            FROM stations s WHERE s.station_key = station_service.station_key),
         remote_station_id)
 WHERE service = 'aprs';

UPDATE uploader SET api_key = NULL, aprs_passcode = NULL;
