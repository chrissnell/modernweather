const { test } = require('node:test');
const assert = require('node:assert');

global.WeatherUtils = require('./weather-utils.js');
const utils = require('./portal-utils.js');

const station = (metrics, extra = {}) => Object.assign(
  { id: 1, name: 's', metrics, status: 'online', weather: {}, units: {}, labels: {} }, extra);

const davis = station(['out_temp', 'out_humidity', 'wind_speed', 'rain_today']);
const gauge = station(['snow_depth', 'snow_24h', 'snow_distance']);
const both = station(['out_temp', 'snow_depth']);
const aq = station(['out_temp', 'pm25', 'co2']);

test('a snow gauge is a station that reports snow depth', () => {
  assert.strictEqual(utils.isSnowGauge(gauge), true);
  assert.strictEqual(utils.isSnowGauge(both), true);
  assert.strictEqual(utils.isSnowGauge(davis), false);
  assert.strictEqual(utils.isSnowGauge(station(undefined)), false);
});

test('the Snow tab shows snow gauges and the weather tabs show weather stations', () => {
  const all = [davis, gauge, both];
  assert.deepStrictEqual(utils.stationsForTab(all, 'snow'), [gauge, both]);
  for (const tab of ['temperature', 'wind', 'barometer', 'humidity', 'rainfall']) {
    assert.deepStrictEqual(utils.stationsForTab(all, tab), [davis, both], tab);
  }
});

test('the Air Quality tab shows air-quality stations', () => {
  assert.deepStrictEqual(utils.stationsForTab([davis, gauge, aq], 'airquality'), [aq]);
});

test('status maps to traffic-light classes', () => {
  assert.strictEqual(utils.statusClass('online'), 'online');
  assert.strictEqual(utils.statusClass('stale'), 'warning');
  assert.strictEqual(utils.statusClass('offline'), 'error');
  assert.strictEqual(utils.statusClass(undefined), 'error');
});

test('status text comes from the server status', () => {
  assert.strictEqual(utils.getStatusText({ status: 'online' }), 'Online');
  assert.strictEqual(utils.getStatusText({ status: 'stale' }), 'Stale data');
  assert.strictEqual(utils.getStatusText({ status: 'offline' }), 'Offline');
});

test('values come from v2 keys, rain from rain_today', () => {
  const s = station(davis.metrics, {
    weather: { out_temp: 21.5, out_humidity: 40, rain_today: 2.5, day_rain: 9, wind_speed: 12, barometer: 1012,
      snow_depth: 31.2 },
  });
  assert.strictEqual(utils.getDataValue(s, 'temperature'), 21.5);
  assert.strictEqual(utils.getDataValue(s, 'rainfall'), 2.5);
  assert.strictEqual(utils.getDataValue(s, 'wind'), 12);
  assert.strictEqual(utils.getDataValue(s, 'barometer'), 1012);
  assert.strictEqual(utils.getDataValue(s, 'snow'), 31.2);
  assert.strictEqual(utils.getDataValue(station([], { weather: { out_temp: 0 } }), 'temperature'), 0);
  assert.strictEqual(utils.getDataValue(station([], { weather: null }), 'temperature'), null);
});

test('marker text carries the unit where the marker always did', () => {
  assert.strictEqual(utils.formatDataValue(2.54, 'rainfall', 'in'), '2.5"');
  assert.strictEqual(utils.formatDataValue(2.54, 'rainfall', 'mm'), '2.5mm');
  assert.strictEqual(utils.formatDataValue(31.2, 'snow', 'cm'), '31cm');
  assert.strictEqual(utils.formatDataValue(12.3, 'snow', 'in'), '12.3"');
  assert.strictEqual(utils.formatDataValue(1012.4, 'barometer', 'hPa'), '1012');
  assert.strictEqual(utils.formatDataValue(29.92, 'barometer', 'inHg'), '29.9');
  assert.strictEqual(utils.formatDataValue(null, 'rainfall', 'mm'), '--');
});

test('colours compare in US units whatever the unit shown', () => {
  assert.strictEqual(utils.getDataColor(32.3, 'temperature', 'degC'), utils.getDataColor(90, 'temperature', 'degF'));
  assert.strictEqual(utils.getDataColor(30.5, 'snow', 'cm'), utils.getDataColor(12, 'snow', 'in'));
  assert.strictEqual(utils.getDataColor(1000, 'barometer', 'hPa'), utils.getDataColor(29.53, 'barometer', 'inHg'));
  assert.strictEqual(utils.getDataColor(null, 'temperature', 'degC'), '#7f8c8d');
});

test('popup values carry the catalogue label', () => {
  assert.strictEqual(utils.formatTemperature(21.5, '°C'), '22°C');
  assert.strictEqual(utils.formatTemperature(0, '°C'), '0°C');
  assert.strictEqual(utils.formatTemperature(null, '°C'), '--');
  assert.strictEqual(utils.formatPressure(1012.44, 'hPa', 'hPa'), '1012.4 hPa');
  assert.strictEqual(utils.formatPressure(29.921, 'inHg', 'inHg'), '29.92 inHg');
  assert.strictEqual(utils.formatWindSpeed(11.6, 'km/h'), '12 km/h');
  assert.strictEqual(utils.formatHumidity(40.4), '40%');
});

test('the wind direction comes from wind_dir', () => {
  assert.strictEqual(utils.getWindDirection({ wind_dir: 220 }), 220);
  assert.strictEqual(utils.getWindDirection({ wind_dir: 0 }), 0);
  assert.strictEqual(utils.getWindDirection({}), null);
  assert.strictEqual(utils.getWindDirectionText({ wind_dir: 220 }), 'SW');
});

test('the wind arrow colour reads the speed in mph', () => {
  const s = station([], { weather: { wind_speed: 64.4 }, units: { wind_speed: 'km/h' } });
  assert.ok(Math.abs(utils.toUsSpeed(s) - 40.017) < 0.01);
  assert.strictEqual(utils.toUsSpeed(station([], { weather: {} })), 0);
});

test('the Air Quality tab shows the higher of the computed PM2.5 and PM10 indexes', () => {
  const reading = (weather) => station(['pm25', 'co2'], { weather });
  assert.strictEqual(utils.getDataValue(reading({ aqi_pm25: 42, aqi_pm10: 57 }), 'airquality'), 57);
  assert.strictEqual(utils.getDataValue(reading({ aqi_pm25: 42 }), 'airquality'), 42);
  assert.strictEqual(utils.getDataValue(reading({ pm25: 10, aqi_pm25_aqin: 7 }), 'airquality'), null);
});

test('a station with nothing to classify it by stays on the weather tabs, marked by its status', () => {
  const dead = station([], { id: 9, status: 'offline' });
  const dropout = station(['out_humidity', 'wind_speed'], { id: 10 });
  for (const tab of ['temperature', 'wind', 'barometer', 'humidity', 'rainfall']) {
    assert.deepStrictEqual(utils.stationsForTab([davis, dead, dropout], tab), [davis, dead, dropout], tab);
  }
  assert.deepStrictEqual(utils.stationsForTab([gauge, dead], 'snow'), [gauge]);
  assert.deepStrictEqual(utils.stationsForTab([aq, dead], 'airquality'), [aq]);
  assert.strictEqual(utils.getMarkerClass(dead, 'temperature'), 'error', 'the offline marker');
  assert.strictEqual(utils.getMarkerClass(dropout, 'temperature'), 'no-data');
});
