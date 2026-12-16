const { test } = require('node:test');
const assert = require('node:assert');

global.WeatherUtils = require('./weather-utils.js');
global.moment = require('./moment.min.js');
const service = require('./weather-data-service.js');

const reading = (units, values) => ({ station: 1, time: '2026-12-15T21:40:26Z', units, values });

test('live values come from the reading, dew point and feels-like included', () => {
  const r = reading(
    { out_temp: 'degC', dew_point: 'degC', feels_like: 'degC', barometer: 'hPa', rain_today: 'mm',
      rain_24h: 'mm', wind_speed: 'km/h', wind_gust: 'km/h', wind_dir: 'deg' },
    { out_temp: 20, dew_point: 9.3, feels_like: 18.6, barometer: 1013.25, rain_today: 2.54,
      rain_24h: null, wind_speed: 11.4, wind_gust: 20.6, wind_dir: 220, day_rain: 9 }
  );
  const shown = service.processLiveWeatherData(r);
  assert.strictEqual(shown.temperature, '20');
  assert.strictEqual(shown.dewPoint, '9');
  assert.strictEqual(shown.feelsLike, '19');
  assert.strictEqual(shown.barometer, '1013.3');
  assert.strictEqual(shown.rainToday, '2.5', 'rain today is the derived rain_today, not day_rain');
  assert.strictEqual(shown.rain24hr, '--');
  assert.strictEqual(shown.windSpeed, 11);
  assert.strictEqual(shown.windGusts, 21);
  assert.strictEqual(shown.windDirection, 'SW');
  assert.strictEqual(shown.windDegrees, 220);
});

test('US readings keep two decimals for rain and pressure', () => {
  const shown = service.processLiveWeatherData(reading(
    { barometer: 'inHg', rain_today: 'in' }, { barometer: 29.8486, rain_today: 0.1 }));
  assert.strictEqual(shown.barometer, '29.85');
  assert.strictEqual(shown.rainToday, '0.10');
});

test('sun times show in the station time zone and the moon as a percentage', () => {
  const sky = service.processSky({
    sun: { sunrise: '2026-12-15T14:21:00Z', sunset: '2026-12-15T23:33:00Z' },
    moon: { phase: 'Waxing Crescent', illumination: 0.37, age_days: 6.1, crescent_angle: -121.5 },
  }, 'America/Denver');
  assert.deepStrictEqual(sky, {
    sunrise: '7:21 AM', sunset: '4:33 PM', moonPhaseName: 'Waxing Crescent',
    moonIllumination: 37, moonAge: 6.1, moonCrescentAngle: -121.5,
  });
  const shown = service.processLiveWeatherData(reading({}, {}), sky);
  assert.strictEqual(shown.sunrise, '7:21 AM');
  assert.strictEqual(shown.moonIllumination, 37);
  assert.strictEqual(shown.moonCrescentAngle, -121.5);
  assert.strictEqual(service.processLiveWeatherData(reading({}, {}), {}).moonCrescentAngle, 0);
});

test('snow values come from the snow station, with no value as null', () => {
  const snow = service.processSnowData(reading({}, { snow_depth: 31.2, snow_24h: 4.8, snow_72h: null }));
  assert.strictEqual(snow.depth, 31.2);
  assert.strictEqual(snow.last24, 4.8);
  assert.strictEqual(snow.last72, null);
  assert.ok(Math.abs(snow.accumulationRate - 0.2) < 1e-9);
  assert.strictEqual(service.processSnowData(null).depth, null);
});

test('snow depth and rate are the ones the gauge reports, as /snow served them', () => {
  const snow = service.processSnowData(reading({},
    { snow_depth: 120, snow_depth_corrected: 4.7, snow_24h: 4.8, snowfall_rate: 0.3 }));
  assert.strictEqual(snow.depth, 4.7);
  assert.strictEqual(snow.accumulationRate, 0.3);
  const calm = service.processSnowData(reading({}, { snow_24h: 4.8, snowfall_rate: 0 }));
  assert.ok(Math.abs(calm.accumulationRate - 0.2) < 1e-9, 'no current rate falls back to the day');
});

test('air quality reads the extra values PM1, PM10, TVOC and NOx are kept in', () => {
  const aq = service.processAirQualityData(reading({}, {
    pm25: 6.7, co2: 692, extra_float1: 1.5, extra_float2: 2, extra_float3: 3.25 }));
  assert.deepStrictEqual(aq, { pm25: 6.7, pm10: 2, pm1: 1.5, co2: 692, tvoc: 3.25, nox: null });
});

test('the station ids come from the station list by name', () => {
  const body = { stations: [{ id: 1, name: 'davis' }, { id: 3, name: 'gauge' }] };
  assert.strictEqual(service.findStationId(body, 'gauge'), 3);
  assert.strictEqual(service.findStationId(body, 'nope'), null);
  assert.strictEqual(service.findStationId(null, 'gauge'), null);
});

test('one readings response is split by station', () => {
  const body = { readings: [{ station: 1, values: {} }, { station: 3, values: { snow_depth: 2 } }] };
  assert.strictEqual(service.readingFor(body, 3).values.snow_depth, 2);
  assert.strictEqual(service.readingFor(body, 4), null);
  assert.strictEqual(service.readingFor(body, null), null);
});

const FORECAST = {
  station: 1,
  updated: '2026-10-28T15:45:12Z',
  units: { high_temp: 'degC', low_temp: 'degC', temp: 'degC', snow: 'cm', precipitation: 'mm' },
  periods: [
    { time: '2026-10-28T06:00:00Z', high_temp: 9, low_temp: -4, temp: 2, pop: 10, precipitation: 0,
      snow: 0, weather: 'Mostly Sunny', weather_code: ':FW:', icon: 'x' },
    { time: '2026-10-29T06:00:00Z', high_temp: 8, low_temp: -5, temp: 1, pop: 70, precipitation: 7.9,
      snow: 8.9, weather: 'Snow Showers', weather_code: 'S:R:S', icon: 'y' },
  ],
};

const CATALOGUE = { units: { cm: { label: 'cm' }, mm: { label: 'mm' } } };

test('the week forecast takes the v2 fields and labels amounts in their unit', () => {
  const week = service.processForecastData(FORECAST, 'week', CATALOGUE);
  assert.strictEqual(week.length, 2);
  assert.strictEqual(week[0].dayName, 'Today');
  assert.strictEqual(week[0].highTemp, 9);
  assert.strictEqual(week[0].lowTemp, -4);
  assert.strictEqual(week[0].weather, 'Mostly Sunny');
  assert.strictEqual(week[0].precipAmount, '');
  assert.strictEqual(week[1].precipType, 'snow');
  assert.strictEqual(week[1].precipAmount, '8.9 cm');
});

test('inches keep the inch mark', () => {
  const us = Object.assign({}, FORECAST, { units: { snow: 'in', precipitation: 'in' } });
  assert.strictEqual(service.processForecastData(us, 'week', CATALOGUE)[1].precipAmount, '8.9"');
});

test('the day forecast takes the hourly temperature', () => {
  const day = service.processForecastData(FORECAST, 'day', CATALOGUE);
  assert.strictEqual(day[0].temp, 2);
  assert.strictEqual(day[0].precipAmount, '10%');
  assert.strictEqual(day[1].precipAmount, '8.9 cm');
});

test('no forecast is null', () => {
  assert.strictEqual(service.processForecastData(null, 'week'), null);
  assert.strictEqual(service.processForecastData({ periods: [] }, 'nope'), null);
});

test('chart history names its metrics, so the series do not hang on the newest reading', async () => {
  const urls = [];
  const fetch = WeatherUtils.fetchWithTimeout;
  WeatherUtils.fetchWithTimeout = async (url) => { urls.push(url); return {}; };
  try {
    await service.fetchChartData(168, { primary: 1, snow: 2, airQuality: 3 });
  } finally {
    WeatherUtils.fetchWithTimeout = fetch;
  }
  const metrics = (id) => {
    const url = urls.find(u => u.startsWith('/data/v2/stations/' + id + '/history?'));
    assert.ok(url, 'station ' + id + ' was asked');
    assert.ok(url.includes('range=168h'), url);
    return new URL(url, 'http://x').searchParams.get('metrics').split(',');
  };
  const primary = metrics(1);
  assert.ok(primary.includes('out_temp') && primary.includes('wind_dir'), primary.join());
  assert.ok(!primary.includes('snow_depth'), 'the snow station has its own request');
  assert.ok(metrics(2).includes('snow_depth_corrected'));
  assert.ok(metrics(3).includes('pm25'));
});

test('without a snow station, the weather station is asked for the snow depth', async () => {
  const urls = [];
  const fetch = WeatherUtils.fetchWithTimeout;
  WeatherUtils.fetchWithTimeout = async (url) => { urls.push(url); return {}; };
  try {
    await service.fetchChartData(24, { primary: 1, snow: null, airQuality: null });
  } finally {
    WeatherUtils.fetchWithTimeout = fetch;
  }
  assert.strictEqual(urls.length, 1);
  assert.ok(urls[0].includes('snow_depth_corrected'), urls[0]);
});

test('the history metrics cover every series a chart reads', () => {
  global.window = global.window || { matchMedia: () => ({ matches: false }) };
  const charts = require('./weather-charts.js');
  const read = new Set();
  const history = {
    time: [], units: {},
    series: new Proxy({}, { get: (_, key) => { read.add(key); return undefined; } })
  };
  for (const chart of Object.keys(charts.chartTypeConfigs)) {
    charts.processChartData(history, chart);
    charts.getAdditionalSeriesData(history, chart);
  }
  const asked = new Set(Object.values(service.HISTORY_METRICS).flat());
  const missing = [...read].filter(k => typeof k === 'string' && !asked.has(k));
  assert.deepStrictEqual(missing, []);
});

test('a reading is live only within ten minutes of its time', () => {
  const now = Date.parse('2026-12-15T15:00:00Z');
  const at = (iso) => ({ station: 1, time: iso, units: {}, values: { out_temp: 40 } });
  assert.deepStrictEqual(service.liveState(at('2026-12-15T09:00:00Z'), now),
    { live: false, ageSeconds: 21600 });
  assert.deepStrictEqual(service.liveState(at('2026-12-15T14:59:30Z'), now),
    { live: true, ageSeconds: 30 });
  assert.deepStrictEqual(service.liveState(at('2026-12-15T14:50:00Z'), now),
    { live: true, ageSeconds: 600 });
  assert.deepStrictEqual(service.liveState(at('2026-12-15T14:49:59Z'), now),
    { live: false, ageSeconds: 601 });
  assert.deepStrictEqual(service.liveState({ station: 1, time: null, units: {}, values: {} }, now),
    { live: false, ageSeconds: null });
  assert.deepStrictEqual(service.liveState(null, now), { live: false, ageSeconds: null });
});
