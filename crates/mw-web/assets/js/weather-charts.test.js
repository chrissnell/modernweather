const { test } = require('node:test');
const assert = require('node:assert');

global.WeatherUtils = require('./weather-utils.js');
global.window = { matchMedia: () => ({ matches: false }) };
const charts = require('./weather-charts.js');

const T0 = Date.parse('2026-12-14T00:00:00Z');
const HOUR = 3600 * 1000;
const HISTORY = {
  step: '1h',
  units: { out_temp: 'degC', wind_speed: 'km/h', wind_dir: 'deg', rain_incremental: 'mm',
    feels_like: 'degC', dew_point: 'degC', snow_depth: 'cm', snow_depth_corrected: 'cm' },
  time: ['2026-12-14T00:00:00Z', '2026-12-14T01:00:00Z', '2026-12-14T02:00:00Z'],
  series: {
    out_temp: { mean: [1.5, null, -2] },
    feels_like: { mean: [1.5, null, -6] },
    dew_point: { mean: [-3.1, null, -8] },
    snow_depth: { mean: [30, 12, 31] },
    snow_depth_corrected: { mean: [30.5, 30.5, null] },
    wind_speed: { mean: [10, 12, 14] },
    wind_dir: { circular_mean: [90, null, 270] },
    rain_incremental: { total: [0, 0.2, null] },
  },
};
const CATALOGUE = { units: { degC: { label: '°C' }, 'km/h': { label: 'km/h' }, mm: { label: 'mm' } } };

test('a chart takes its metric and aggregate from the history, gaps kept', () => {
  assert.deepStrictEqual(charts.processChartData(HISTORY, 'temperature'),
    [[T0, 1.5], [T0 + HOUR, null], [T0 + 2 * HOUR, -2]]);
  assert.deepStrictEqual(charts.processChartData(HISTORY, 'rainfall'),
    [[T0, 0], [T0 + HOUR, 0.2], [T0 + 2 * HOUR, null]]);
  assert.deepStrictEqual(charts.processChartData(HISTORY, 'barometer'), []);
  assert.deepStrictEqual(charts.processChartData(null, 'temperature'), []);
});

test('wind vectors pair the mean speed with the circular mean direction', () => {
  assert.deepStrictEqual(charts.processChartData(HISTORY, 'winddirection'),
    [[T0, 0, 10, 90], [T0 + 2 * HOUR, 0, 14, 270]]);
});

test('the temperature chart adds feels-like and dew point from the history', () => {
  const [feels, dew] = charts.getAdditionalSeriesData(HISTORY, 'temperature');
  assert.strictEqual(feels.name, 'Feels Like');
  assert.deepStrictEqual(feels.data, [[T0, 1.5], [T0 + HOUR, null], [T0 + 2 * HOUR, -6]]);
  assert.strictEqual(dew.name, 'Dewpoint');
  assert.deepStrictEqual(dew.data, [[T0, -3.1], [T0 + HOUR, null], [T0 + 2 * HOUR, -8]]);
});

test('the snow chart adds the depth with the dips removed where there is one', () => {
  const [estimated] = charts.getAdditionalSeriesData(HISTORY, 'snowdepth');
  assert.strictEqual(estimated.name, 'Estimated Depth (Dips Removed)');
  assert.deepStrictEqual(estimated.data, [[T0, 30.5], [T0 + HOUR, 30.5]]);
  assert.deepStrictEqual(charts.getAdditionalSeriesData({ ...HISTORY, series: {} }, 'snowdepth'), []);
});

test('axis and tooltip units follow the history', () => {
  assert.deepStrictEqual(charts.unitOptions('temperature', HISTORY, CATALOGUE), { yAxisLabel: '°C', unit: '°C' });
  assert.deepStrictEqual(charts.unitOptions('rainfall', HISTORY, CATALOGUE), { yAxisLabel: 'mm', unit: ' mm' });
  assert.match(charts.unitOptions('winddirection', HISTORY, CATALOGUE).tooltipFormat.pointFormat, /km\/h/);
  assert.deepStrictEqual(charts.unitOptions('humidity', HISTORY, CATALOGUE), {});
  assert.deepStrictEqual(charts.unitOptions('barometer', HISTORY, CATALOGUE), {});
});
