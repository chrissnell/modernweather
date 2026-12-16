// Weather Dashboard Data Service Module
// This module handles all API calls and data fetching. Everything comes from the
// data API v2 (/data/v2), in the units the website is set to: the page never
// passes `units`.

const WeatherDataService = (function() {
    'use strict';

    // Precip glyphs from the Weathericons font, matching the condition-icon map
    // the server applies in internal/controllers/aerisweather/controller.go.
    const WEATHER_ICON = { rain: '', snow: '' };

    const V2 = '/data/v2';
    const endpoints = {
        stations: V2 + '/stations',
        metrics: V2 + '/metrics',
        readings: (ids) => V2 + '/readings?stations=' + ids.join(','),
        history: (id, hours, metrics) =>
            V2 + '/stations/' + id + '/history?range=' + hours + 'h&metrics=' + metrics.join(','),
        forecast: (id, span) => V2 + '/stations/' + id + '/forecast?span=' + span,
        alerts: (id) => V2 + '/stations/' + id + '/alerts',
        almanac: (id) => V2 + '/stations/' + id + '/almanac'
    };

    const fetchStations = async () => WeatherUtils.fetchWithTimeout(endpoints.stations);

    // Unit labels; changes only when the software does.
    const fetchCatalogue = async () => WeatherUtils.fetchWithTimeout(endpoints.metrics);

    // What each station's charts draw. Named rather than left to the server, which
    // would otherwise go by the station's newest reading. Every key must have a
    // history in the registry: the server refuses the whole request otherwise.
    const HISTORY_METRICS = {
        primary: ['out_temp', 'feels_like', 'dew_point', 'out_humidity', 'barometer', 'wind_speed',
            'wind_dir', 'rain_incremental', 'solar_watts', 'potential_solar_watts',
            'station_battery_voltage'],
        snow: ['snow_depth', 'snow_depth_corrected'],
        airQuality: ['pm25', 'extra_float2', 'extra_float3', 'extra_float4', 'co2']
    };

    const fetchHistory = async (stationId, hours, metrics) =>
        WeatherUtils.fetchWithTimeout(endpoints.history(stationId, hours, metrics));

    // span is 'daily' or 'hourly'.
    const fetchForecast = async (stationId, span) =>
        WeatherUtils.fetchWithTimeout(endpoints.forecast(stationId, span));

    // null on failure, like every fetch here
    const fetchAlerts = async (stationId) => WeatherUtils.fetchWithTimeout(endpoints.alerts(stationId));

    const fetchAlmanac = async (stationId) => WeatherUtils.fetchWithTimeout(endpoints.almanac(stationId));

    // The id of the station with this name, from GET /data/v2/stations.
    const findStationId = (stationsBody, name) => {
        if (!stationsBody || !Array.isArray(stationsBody.stations) || !name) return null;
        const station = stationsBody.stations.find(s => s.name === name);
        return station ? station.id : null;
    };

    const findStation = (stationsBody, id) => {
        if (!stationsBody || !Array.isArray(stationsBody.stations)) return null;
        return stationsBody.stations.find(s => s.id === id) || null;
    };

    const readingFor = (readingsBody, id) => {
        if (id == null || !readingsBody || !Array.isArray(readingsBody.readings)) return null;
        return readingsBody.readings.find(r => r.station === id) || null;
    };

    // How long a reading counts as live: the server's `online` status uses the same.
    const LIVE_SECONDS = 600;

    // Whether a reading is live at `now` (ms), and its age in seconds; the age is null
    // when there is no reading. /readings answers whatever the reading's age.
    const liveState = (reading, now = Date.now()) => {
        const t = reading && reading.time ? Date.parse(reading.time) : NaN;
        if (!Number.isFinite(t)) return { live: false, ageSeconds: null };
        const ageSeconds = Math.max(0, Math.round((now - t) / 1000));
        return { live: ageSeconds <= LIVE_SECONDS, ageSeconds };
    };

    // One request for the weather, snow and air-quality stations' latest readings.
    const fetchLiveData = async (ids) => {
        const wanted = [ids.primary, ids.snow, ids.airQuality].filter((id, i, all) =>
            id != null && all.indexOf(id) === i);
        if (!wanted.length) return { weather: null, snow: null, airQuality: null };
        const body = await WeatherUtils.fetchWithTimeout(endpoints.readings(wanted));
        return {
            weather: readingFor(body, ids.primary),
            snow: readingFor(body, ids.snow),
            airQuality: readingFor(body, ids.airQuality)
        };
    };

    // Chart history for the weather station and, when configured, the snow and
    // air-quality stations.
    // Without a snow station the snow chart draws from the weather station.
    const fetchChartData = async (hours, ids) => {
        const primary = ids.snow != null
            ? HISTORY_METRICS.primary
            : HISTORY_METRICS.primary.concat(HISTORY_METRICS.snow);
        const [mainData, snowData, airQualityData] = await Promise.all([
            ids.primary != null ? fetchHistory(ids.primary, hours, primary) : null,
            ids.snow != null ? fetchHistory(ids.snow, hours, HISTORY_METRICS.snow) : null,
            ids.airQuality != null
                ? fetchHistory(ids.airQuality, hours, HISTORY_METRICS.airQuality)
                : null
        ]);
        return { mainData, snowData, airQualityData };
    };

    const valuesOf = (reading) => (reading && reading.values) || {};
    const unitOf = (reading, key) => (reading && reading.units && reading.units[key]) || null;
    const rounded = (v) => (v != null ? Math.round(parseFloat(v)) : '--');

    // A reading's values as the page shows them. Dew point and feels-like come
    // from the server; sun and moon from the almanac.
    const processLiveWeatherData = (reading, sky = {}) => {
        if (!reading) return null;
        const v = valuesOf(reading);
        const rain = (key) => WeatherUtils.formatValue(v[key], WeatherUtils.places(unitOf(reading, key), 2));

        return {
            // Temperature & Atmospheric
            temperature: WeatherUtils.formatTemperatureValue(v.out_temp),
            feelsLike: WeatherUtils.formatTemperatureValue(v.feels_like),
            humidity: WeatherUtils.formatValue(v.out_humidity, 1),
            dewPoint: WeatherUtils.formatTemperatureValue(v.dew_point),
            barometer: WeatherUtils.formatValue(v.barometer, WeatherUtils.places(unitOf(reading, 'barometer'), 2)),
            solar: WeatherUtils.formatValue(v.solar_watts, 1),
            skyConditions: WeatherUtils.calculateSkyConditions(v.solar_watts, v.potential_solar_watts),

            // Wind
            windSpeed: rounded(v.wind_speed),
            windGusts: rounded(v.wind_gust),
            windDirection: WeatherUtils.cardinal(v.wind_dir),
            windDegrees: v.wind_dir != null ? Math.round(v.wind_dir) : '--',

            // Precipitation
            rainToday: rain('rain_today'),
            rainRate: rain('rain_rate'),
            rain24hr: rain('rain_24h'),
            rain48hr: rain('rain_48h'),
            rain72hr: rain('rain_72h'),
            rainStormTotal: rain('rain_storm_total'),

            // Battery
            batteryVoltage: v.station_battery_voltage,

            // Sun times
            sunrise: sky.sunrise || null,
            sunset: sky.sunset || null,

            // Moon phase
            moonPhaseName: sky.moonPhaseName || null,
            moonIllumination: sky.moonIllumination != null ? sky.moonIllumination : null,
            moonAge: sky.moonAge || null,
            moonCrescentAngle: sky.moonCrescentAngle != null ? sky.moonCrescentAngle : 0,

            raw: reading
        };
    };

    // Sun and moon from GET .../almanac, in the station's time zone.
    const processSky = (almanac, timeZone) => {
        if (!almanac) return {};
        const sun = almanac.sun || {};
        const moon = almanac.moon || {};
        return {
            sunrise: WeatherUtils.formatClock(sun.sunrise, timeZone),
            sunset: WeatherUtils.formatClock(sun.sunset, timeZone),
            moonPhaseName: moon.phase || null,
            moonIllumination: moon.illumination != null ? Math.round(moon.illumination * 100) : null,
            moonAge: moon.age_days != null ? moon.age_days : null,
            moonCrescentAngle: moon.crescent_angle != null ? moon.crescent_angle : null
        };
    };

    // The snow station's reading as the page shows it: the depth and rate the snow
    // components report, the rate falling back to the last day's average.
    const processSnowData = (reading) => {
        const v = valuesOf(reading);
        const depth = v.snow_depth_corrected != null ? v.snow_depth_corrected : v.snow_depth;
        return {
            depth: depth != null ? depth : null,
            last24: v.snow_24h != null ? v.snow_24h : null,
            last72: v.snow_72h != null ? v.snow_72h : null,
            stormTotal: v.snow_storm_total != null ? v.snow_storm_total : null,
            seasonTotal: v.snow_season_total != null ? v.snow_season_total : null,
            accumulationRate: v.snowfall_rate > 0 ? v.snowfall_rate
                : (v.snow_24h != null && v.snow_24h > 0 ? v.snow_24h / 24 : 0)
        };
    };

    // The air-quality station's reading. PM1.0, PM10, TVOC and NOx are stored in
    // extra_float1..4.
    const processAirQualityData = (reading) => {
        if (!reading) return null;
        const v = valuesOf(reading);
        const of = (key) => (v[key] != null ? v[key] : null);
        return {
            pm25: of('pm25'),
            pm10: of('extra_float2'),
            pm1: of('extra_float1'),
            co2: of('co2'),
            tvoc: of('extra_float3'),
            nox: of('extra_float4')
        };
    };

    // A forecast amount with its unit: 0.31" for inches, as before, else "8 mm".
    const amountText = (value, unitCode, catalogue) => {
        if (value == null) return '';
        if (unitCode === 'in') return value + '"';
        return value + ' ' + WeatherUtils.labelFor(catalogue, unitCode);
    };

    // Forecast periods for the band. type is 'week' or 'day'.
    const processForecastData = (data, type, catalogue) => {
        if (!data || !Array.isArray(data.periods)) return null;
        const units = data.units || {};
        const precipFor = (period, isSnow, isRain) => {
            if (isSnow) return amountText(period.snow, units.snow, catalogue);
            if (isRain) return amountText(period.precipitation, units.precipitation, catalogue);
            return null;
        };

        if (type === 'week') {
            return data.periods.slice(0, 10).map((period, i) => {
                const date = new Date(period.time);
                const isSnow = WeatherUtils.isSnowWeather(period.weather_code);
                const isRain = WeatherUtils.isRainWeather(period.weather_code);

                let dayName;
                if (i === 0) {
                    dayName = "Today";
                } else if (i === 1) {
                    dayName = "Tomorrow";
                } else if (i >= 7) {
                    // For days 7+, add "Next" prefix
                    dayName = "Next " + WeatherUtils.getDayName(date.getDay());
                } else {
                    dayName = WeatherUtils.getDayName(date.getDay());
                }

                return {
                    dayName: dayName,
                    // The fallback when a narrow column can't fit the full name.
                    weekday: WeatherUtils.getDayName(date.getDay()).slice(0, 3).toUpperCase(),
                    dateLabel: WeatherUtils.formatShortDate(date),
                    highTemp: period.high_temp,
                    lowTemp: period.low_temp,
                    icon: period.icon,
                    weather: period.weather,
                    pop: period.pop,
                    precipType: isSnow ? 'snow' : (isRain ? 'rain' : 'none'),
                    // Both glyphs come from the Weathericons font the condition
                    // icons use, so neither depends on an OS emoji fallback.
                    precipIcon: isSnow ? WEATHER_ICON.snow : (isRain ? WEATHER_ICON.rain : ''),
                    precipAmount: precipFor(period, isSnow, isRain) || ''
                };
            });
        } else if (type === 'day') {
            return data.periods.slice(0, 24).map((period, i) => {
                const date = moment(period.time);
                const isSnow = WeatherUtils.isSnowWeather(period.weather_code);
                const isRain = WeatherUtils.isRainWeather(period.weather_code);

                return {
                    time: (date.hour() === 0 || i === 0)
                        ? date.format("h A") + '<br>' + date.format("ddd")
                        : date.format("h A"),
                    shortTime: date.format("hA").toLowerCase(),
                    minuteOfDay: date.hour() * 60 + date.minute(),
                    temp: period.temp,
                    icon: period.icon,
                    weather: period.weather,
                    pop: period.pop,
                    precipType: isSnow ? 'snow' : (isRain ? 'rain' : 'none'),
                    precipIcon: isSnow ? WEATHER_ICON.snow : (isRain ? WEATHER_ICON.rain : ''),
                    precipAmount: precipFor(period, isSnow, isRain) || period.pop + '%'
                };
            });
        }

        return null;
    };

    // Public API
    return {
        // Raw fetch methods
        fetchStations,
        fetchCatalogue,
        fetchHistory,
        HISTORY_METRICS,
        fetchForecast,
        fetchAlerts,
        fetchAlmanac,

        // Helper methods
        findStationId,
        findStation,
        readingFor,
        liveState,

        // Combined fetch methods
        fetchLiveData,
        fetchChartData,

        // Data processing methods
        processLiveWeatherData,
        processSky,
        processSnowData,
        processAirQualityData,
        processForecastData
    };
})();

// Make available globally if needed
if (typeof module !== 'undefined' && module.exports) {
    module.exports = WeatherDataService;
}
