-- Which thermometer a snow gauge's totals consult: another station's key, and which of
-- that station's temperature readings. Both NULL (the default) is "none".
--
-- Read in one case only: the depth drops, comes back within eight hours, and rises well
-- above where it was. Temperature then decides between melt-then-snow and a sensor dip.
--
-- No foreign key: SQLite cannot add one by `ALTER TABLE`, so deleting a station clears
-- the references to it in `mw_store::config_admin`.
ALTER TABLE stations ADD COLUMN snow_reference_temp_station TEXT;
ALTER TABLE stations ADD COLUMN snow_reference_temp_metric TEXT;
