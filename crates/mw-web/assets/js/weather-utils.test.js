const { test } = require('node:test');
const assert = require('node:assert');
const utils = require('./weather-utils.js');

const CATALOGUE = {
  units: {
    degF: { label: '°F', quantities: ['temperature'] },
    degC: { label: '°C', quantities: ['temperature'] },
    'km/h': { label: 'km/h', quantities: ['speed'] },
    percent: { label: '%', quantities: [] },
    unitless: { label: '', quantities: [] },
  },
  metrics: {},
};

const HISTORY = {
  station: 1,
  step: '1h',
  units: { out_temp: 'degC', rain_incremental: 'mm' },
  time: ['2026-12-14T00:00:00Z', '2026-12-14T01:00:00Z', '2026-12-14T02:00:00Z'],
  series: {
    out_temp: { mean: [1.5, null, -2], min: [1, null, -3], max: [2, null, -1] },
    rain_incremental: { total: [0, 0.2, null] },
  },
};

test('labelFor gives the catalogue label for a unit code', () => {
  assert.strictEqual(utils.labelFor(CATALOGUE, 'degC'), '°C');
  assert.strictEqual(utils.labelFor(CATALOGUE, 'km/h'), 'km/h');
  assert.strictEqual(utils.labelFor(CATALOGUE, 'percent'), '%');
});

test('labelFor gives an empty label for a unitless value', () => {
  assert.strictEqual(utils.labelFor(CATALOGUE, 'unitless'), '');
});

test('labelFor falls back to the code when the catalogue does not know it', () => {
  assert.strictEqual(utils.labelFor(CATALOGUE, 'mmHg'), 'mmHg');
  assert.strictEqual(utils.labelFor(null, 'degF'), 'degF');
  assert.strictEqual(utils.labelFor(CATALOGUE, undefined), '');
});

test('columnsToPoints pairs each time with its value', () => {
  const points = utils.columnsToPoints(HISTORY, 'out_temp', 'mean');
  assert.strictEqual(points.length, 3);
  assert.ok(points[0].x instanceof Date);
  assert.strictEqual(points[0].x.toISOString(), '2026-12-14T00:00:00.000Z');
  assert.deepStrictEqual(points.map((p) => p.y), [1.5, null, -2]);
});

test('columnsToPoints keeps an empty bucket as null, so a chart draws a gap', () => {
  const points = utils.columnsToPoints(HISTORY, 'rain_incremental', 'total');
  assert.deepStrictEqual(points.map((p) => p.y), [0, 0.2, null]);
});

test('columnsToPoints is empty for a metric or aggregate the history lacks', () => {
  assert.deepStrictEqual(utils.columnsToPoints(HISTORY, 'barometer', 'mean'), []);
  assert.deepStrictEqual(utils.columnsToPoints(HISTORY, 'rain_incremental', 'mean'), []);
  assert.deepStrictEqual(utils.columnsToPoints(null, 'out_temp', 'mean'), []);
});

test('toFahrenheit converts Celsius and leaves Fahrenheit alone', () => {
  assert.strictEqual(utils.toFahrenheit(0, 'degC'), 32);
  assert.strictEqual(utils.toFahrenheit(100, 'degC'), 212);
  assert.strictEqual(utils.toFahrenheit(-40, 'degC'), -40);
  assert.strictEqual(utils.toFahrenheit(68, 'degF'), 68);
  assert.strictEqual(utils.toFahrenheit(null, 'degC'), null);
});

test('fromFahrenheit is the inverse, for thresholds kept in Fahrenheit', () => {
  assert.strictEqual(utils.fromFahrenheit(32, 'degC'), 0);
  assert.strictEqual(utils.fromFahrenheit(50, 'degC'), 10);
  assert.strictEqual(utils.fromFahrenheit(50, 'degF'), 50);
});

test('toUs brings every convertible unit back to the US unit', () => {
  const close = (a, b) => assert.ok(Math.abs(a - b) < 1e-5, `${a} != ${b}`);
  close(utils.toUs(20, 'degC'), 68);
  close(utils.toUs(1.609344, 'km/h'), 1);
  close(utils.toUs(1, 'm/s'), 2.2369362921);
  close(utils.toUs(1, 'kn'), 1.150779448);
  close(utils.toUs(1013.25, 'hPa'), 29.9212553);
  close(utils.toUs(101.325, 'kPa'), 29.9212553);
  close(utils.toUs(760, 'mmHg'), 29.9212598);
  close(utils.toUs(25.4, 'mm'), 1);
  close(utils.toUs(2.54, 'cm'), 1);
  close(utils.toUs(25.4, 'mm_per_hour'), 1);
  close(utils.toUs(1.609344, 'km'), 1);
  assert.strictEqual(utils.toUs(42, 'mph'), 42);
  assert.strictEqual(utils.toUs(42, 'percent'), 42);
  assert.strictEqual(utils.toUs(null, 'mm'), null);
});

test('fromUs converts a US value into the unit a page shows', () => {
  const close = (a, b) => assert.ok(Math.abs(a - b) < 1e-5, `${a} != ${b}`);
  close(utils.fromUs(1, 'cm'), 2.54);
  close(utils.fromUs(68, 'degC'), 20);
  assert.strictEqual(utils.fromUs(3, 'in'), 3);
});

test('formatValue rounds to the decimals and shows -- for no value', () => {
  assert.strictEqual(utils.formatValue(29.8486, 2), '29.85');
  assert.strictEqual(utils.formatValue(0, 1), '0.0');
  assert.strictEqual(utils.formatValue(null, 2), '--');
  assert.strictEqual(utils.formatValue(undefined, 2), '--');
  assert.strictEqual(utils.formatValue(NaN, 2), '--');
});

test('cardinal names the sixteen compass points', () => {
  assert.strictEqual(utils.cardinal(0), 'N');
  assert.strictEqual(utils.cardinal(220), 'SW');
  assert.strictEqual(utils.cardinal(348.75), 'N');
  assert.strictEqual(utils.cardinal(337.5), 'NNW');
  assert.strictEqual(utils.cardinal(null), '--');
});

test('formatClock shows a time in the station time zone', () => {
  assert.strictEqual(utils.formatClock('2026-12-15T14:21:00Z', 'America/Denver'), '7:21 AM');
  assert.strictEqual(utils.formatClock('2026-12-15T23:33:00Z', 'America/Denver'), '4:33 PM');
  assert.strictEqual(utils.formatClock(null, 'America/Denver'), null);
});

test('places keeps the US decimals except where the unit is a hundred times finer', () => {
  assert.strictEqual(utils.places('in', 2), 2);
  assert.strictEqual(utils.places('inHg', 2), 2);
  assert.strictEqual(utils.places('mm', 2), 1);
  assert.strictEqual(utils.places('mm_per_hour', 2), 1);
  assert.strictEqual(utils.places('hPa', 2), 1);
  assert.strictEqual(utils.places('mmHg', 2), 1);
  assert.strictEqual(utils.places(null, 2), 2);
});

test('an age reads in its largest whole unit', () => {
  assert.strictEqual(utils.formatAge(30), '30s');
  assert.strictEqual(utils.formatAge(90), '1m');
  assert.strictEqual(utils.formatAge(21600), '6h');
  assert.strictEqual(utils.formatAge(2 * 86400 + 5), '2d');
});
