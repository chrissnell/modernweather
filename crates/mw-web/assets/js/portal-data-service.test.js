const { test } = require('node:test');
const assert = require('node:assert');

global.WeatherUtils = require('./weather-utils.js');
const service = require('./portal-data-service.js');

const STATIONS = {
  stations: [
    { id: 1, name: 'davis', location: { latitude: 39.9, longitude: -105.5, altitude: 5906 }, enabled: true,
      status: 'online', last_reading: '2026-12-15T21:40:26Z', metrics: ['out_temp', 'rain_today'],
      website: { title: 'Suncrest', url: 'http://localhost:18080' } },
    { id: 3, name: 'gauge', location: { latitude: 39.91, longitude: -105.51, altitude: 5906 }, enabled: true,
      status: 'stale', last_reading: '2026-12-15T20:00:00Z', metrics: ['snow_depth'] },
    { id: 7, name: 'dead', location: null, enabled: false, status: 'offline', last_reading: null, metrics: [] },
  ],
};
const READINGS = {
  readings: [
    { station: 1, time: '2026-12-15T21:40:26Z', units: { out_temp: 'degC', rain_today: 'mm' },
      values: { out_temp: 6.2, rain_today: 0 } },
    { station: 3, time: '2026-12-15T20:00:00Z', units: { snow_depth: 'cm' }, values: { snow_depth: 10.6 } },
  ],
};
const CATALOGUE = { units: { degC: { label: '°C' }, mm: { label: 'mm' }, cm: { label: 'cm' } } };

test('stations and readings join into what the portal draws, snow gauges included', () => {
  const stations = service.toStations(STATIONS, READINGS, CATALOGUE);
  assert.deepStrictEqual(stations.map((s) => s.name), ['davis', 'gauge', 'dead']);
  const [davis, gauge, dead] = stations;
  assert.strictEqual(davis.latitude, 39.9);
  assert.strictEqual(davis.longitude, -105.5);
  assert.strictEqual(davis.status, 'online');
  assert.strictEqual(davis.lastUpdate.toISOString(), '2026-12-15T21:40:26.000Z');
  assert.deepStrictEqual(davis.weather, { out_temp: 6.2, rain_today: 0 });
  assert.strictEqual(davis.labels.out_temp, '°C');
  assert.strictEqual(davis.website.url, 'http://localhost:18080');
  assert.strictEqual(gauge.status, 'stale', 'status is the server\'s');
  assert.strictEqual(gauge.units.snow_depth, 'cm');
  assert.strictEqual(dead.weather, null);
  assert.strictEqual(dead.lastUpdate, null);
  assert.strictEqual(dead.latitude, null);
  assert.strictEqual(dead.website, null);
});

test('no readings leaves every station without weather', () => {
  const stations = service.toStations(STATIONS, null, CATALOGUE);
  assert.ok(stations.every((s) => s.weather === null));
  assert.deepStrictEqual(service.toStations(null, READINGS, CATALOGUE), []);
});
