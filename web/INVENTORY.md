# Station page data inventory

Everything the old page (`crates/mw-web/templates/weather-station.html`) shows, and where the new page
gets it over `modernweather.data.v2.WeatherData`. The new page must show every row; a row may hide only
when its station or sensor is absent. The Playwright inventory test checks this list.

Stations come from `GetSite().stations`: `weather` (primary), `snow`, `air_quality`.

## Header

| Item | Source |
|---|---|
| Site title | `GetSite.title` |
| Live indicator (live / stale / silent) and seconds since last reading | `WatchReadings` arrival time; `Reading.time` |
| Last update | `Reading.time` |
| Station battery voltage and status (Good ≥ 12.6 V, Fair ≥ 12.0 V, else Low) | `Values.station_battery_voltage` (primary) |

## Now

| Item | Source |
|---|---|
| Temperature | `Values.out_temp` |
| Feels like | `Values.feels_like` |
| Sky conditions (from solar vs clear-sky solar) | `Values.solar_watts`, `Values.potential_solar_watts` |
| Today high / low (new on this page; forecast day 0) | `GetForecast(DAILY).periods[0].high_temp/low_temp` |
| Humidity | `Values.out_humidity` |
| Dew point | `Values.dew_point` |
| Barometer | `Values.barometer` |
| Solar | `Values.solar_watts` |
| Sunrise, sunset | `Almanac.sunrise`, `Almanac.sunset` (station time zone) |
| Moon phase name, illumination, age, crescent angle | `Almanac.moon_phase`, `moon_illumination`, `moon_age_days`, `moon_crescent_angle` |

## Wind

| Item | Source |
|---|---|
| Speed | `Values.wind_speed` |
| Gusts | `Values.wind_gust` |
| Direction (cardinal) and degrees | `Values.wind_dir` |
| Rose of the last hour (16 bins) | `GetHistory(range 1 h, step 1 min, wind_speed, wind_dir)` backfill, then `WatchReadings` |

## Rain (primary station)

| Item | Source |
|---|---|
| Today | `Values.rain_today` |
| Rate | `Values.rain_rate` |
| 24 hr / 48 hr / 72 hr | `Values.rain_24h`, `rain_48h`, `rain_72h` |
| Storm total | `Values.rain_storm_total` |

## Snow (snow station)

| Item | Source |
|---|---|
| Depth | `Values.snow_depth_corrected`, else `snow_depth` |
| 24 hr / 72 hr | `Values.snow_24h`, `snow_72h` |
| Storm, season | `Values.snow_storm_total`, `snow_season_total` |
| Accumulation rate | `Values.snowfall_rate` if > 0, else `snow_24h / 24` |

## Air quality (air-quality station), each with a status word and colour

| Item | Source |
|---|---|
| PM2.5 | `Values.pm25` |
| PM10 | `Values.extra_float2` |
| PM1.0 | `Values.extra_float1` |
| CO2 | `Values.co2` |
| TVOC index | `Values.extra_float3` |
| NOx index | `Values.extra_float4` |

## Alerts

| Item | Source |
|---|---|
| Each active alert: level, name, begins, expires, issued, office, summary, full text, sections | `GetAlerts.alerts[]` |

## Radar

| Item | Source |
|---|---|
| Map, play/pause, reset, scrubber, frame time | `GetSite.radar` (enabled, token), `GetSite.location` |

## Forecast

| Item | Source |
|---|---|
| 10 days: day name (Today, Tomorrow, weekday, "Next …" from day 7), short date, icon, condition, high, low | `GetForecast(DAILY).periods[0..10]` |
| 10 days: precipitation chance, amount (snow or rain by condition code), precip icon | `pop`, `snow` / `precipitation`, `weather_code` |
| 24 hours: hour label (weekday at midnight), icon, condition, temperature, chance, amount | `GetForecast(HOURLY).periods[0..24]` |
| Freezing line, colour scale of the band | derived |
| Last updated | `Forecast.updated` |
| Empty state when no forecast | `periods` empty |

## Charts (ranges 24 h, 72 h, 7 days, 30 days, 1 year)

| Chart | Source (`GetHistory.series`) |
|---|---|
| Temperature (with feels like, dew point) | `out_temp`, `feels_like`, `dew_point` |
| Wind speed | `wind_speed` |
| Wind direction | `wind_dir` (circular_mean) |
| Humidity | `out_humidity` |
| Barometer | `barometer` |
| Rainfall | `rain_incremental` (total) |
| Solar (with clear-sky) | `solar_watts`, `potential_solar_watts` |
| Battery voltage | `station_battery_voltage` |
| Snow depth | `snow_depth`, `snow_depth_corrected` (snow station) |
| PM2.5 | `pm25` (air-quality station) |
| PM10 | `extra_float2` |
| CO2 | `co2` |
| TVOC index | `extra_float3` |
| NOx index | `extra_float4` |

## Almanac (all-time extremes, each with its time)

| Record | `Almanac.records` key |
|---|---|
| High temperature | `high_temp` |
| Low temperature | `low_temp` |
| High wind, with direction | `high_wind_speed` (`wind_dir`) |
| Max rain in an hour / a day | `max_rain_hour`, `max_rain_day` |
| Low barometer | `low_barometer` |
| High solar | `high_solar` |
| Low humidity | `low_humidity` |
| Deepest snow, max snow in an hour / a day | `deepest_snow`, `max_snow_hour`, `max_snow_day` |
| High PM2.5, PM10, CO2, TVOC | `high_pm25`, `high_pm10_in`, `high_co2`, `high_tvoc` |
| High AQI PM2.5 / PM10 | `high_aqi_pm25`, `high_aqi_pm10` |

Units for every value come from the message's `units` map and `GetCatalog` labels.
