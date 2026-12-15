const { test } = require('node:test');
const assert = require('node:assert');

global.WeatherUtils = require('./weather-utils.js');
global.window = { matchMedia: () => ({ matches: false }) };
const charts = require('./weather-charts.js');

const T0 = Date.parse('2026-12-14T00:00:00Z');
const HOUR = 3600 * 1000;
const HISTORY = {
  step: '1h',
  units: { out_temp: 'degC', wind_speed: 'km/h', wind_dir: 'deg', rain_incremental: 'mm', wind_chill: 'degC' },
  time: ['2026-12-14T00:00:00Z', '2026-12-14T01:00:00Z', '2026-12-14T02:00:00Z'],
  series: {
    out_temp: { mean: [1.5, null, -2] },
    wind_chill: { mean: [null, null, -6] },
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

test('feels like is the wind chill where there is one, else the temperature', () => {
  const [feels] = charts.getAdditionalSeriesData(HISTORY, 'temperature');
  assert.strictEqual(feels.name, 'Feels Like');
  assert.deepStrictEqual(feels.data, [[T0, 1.5], [T0 + HOUR, null], [T0 + 2 * HOUR, -6]]);
});

test('axis and tooltip units follow the history', () => {
  assert.deepStrictEqual(charts.unitOptions('temperature', HISTORY, CATALOGUE), { yAxisLabel: '°C', unit: '°C' });
  assert.deepStrictEqual(charts.unitOptions('rainfall', HISTORY, CATALOGUE), { yAxisLabel: 'mm', unit: ' mm' });
  assert.match(charts.unitOptions('winddirection', HISTORY, CATALOGUE).tooltipFormat.pointFormat, /km\/h/);
  assert.deepStrictEqual(charts.unitOptions('humidity', HISTORY, CATALOGUE), {});
  assert.deepStrictEqual(charts.unitOptions('barometer', HISTORY, CATALOGUE), {});
});
