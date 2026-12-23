-- The key a program sends in `X-API-Key` to read this website's JSON data API at
-- `/data/v2/*`. Plain text, shown in the admin UI. Empty (the default, existing websites
-- included) turns the JSON API off for the website. The gRPC service ignores it.
ALTER TABLE website ADD COLUMN json_api_key TEXT NOT NULL DEFAULT '';
