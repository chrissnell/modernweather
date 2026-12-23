import { create } from '@bufbuild/protobuf';
import { timestampFromMs } from '@bufbuild/protobuf/wkt';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { ReadingSchema, StationSchema, StationStatus } from '../gen/data_v2_pb';
import { Unit } from '../gen/data_v2_values_pb';
import { CODE, toPortalStations } from './portal';

describe('unit codes', () => {
  it('match the registry name of every unit', () => {
    const rust = readFileSync(join(process.cwd(), '../generated/rust/units.rs'), 'utf8');
    const registry = new Map(
      [...rust.matchAll(/name: "([^"]+)",[^}]*number: Some\((\d+)\)/g)].map((m) => [Number(m[2]), m[1]])
    );
    expect(registry.size).toBeGreaterThan(30);
    expect(Object.fromEntries(Object.entries(CODE).map(([n, c]) => [Number(n), c]))).toEqual(
      Object.fromEntries(registry)
    );
  });
});

describe('toPortalStations', () => {
  const station = create(StationSchema, {
    id: 7n,
    name: 'Ridge',
    location: { latitude: 45.5, longitude: -122.6 },
    enabled: true,
    status: StationStatus.STALE,
    lastReading: timestampFromMs(Date.UTC(2026, 11, 22, 12)),
    metrics: ['out_temp', 'wind_speed', 'aqi_pm25'],
    website: { title: 'Ridge weather', url: 'https://ridge.example' }
  });

  it('keeps metric keys and unit codes as the portal scripts read them', () => {
    const reading = create(ReadingSchema, {
      station: 7n,
      units: { out_temp: Unit.DEG_C, wind_speed: Unit.KM_PER_H, aqi_pm25: Unit.AQI },
      values: { outTemp: 3.5, windSpeed: 12, aqiPm25: 41 }
    });
    const [s] = toPortalStations([station], [reading], { degC: '°C', 'km/h': 'km/h' });
    expect(s).toEqual({
      id: 7,
      name: 'Ridge',
      latitude: 45.5,
      longitude: -122.6,
      enabled: true,
      status: 'stale',
      lastUpdate: new Date(Date.UTC(2026, 11, 22, 12)),
      metrics: ['out_temp', 'wind_speed', 'aqi_pm25'],
      website: { title: 'Ridge weather', url: 'https://ridge.example' },
      weather: { out_temp: 3.5, wind_speed: 12, aqi_pm25: 41 },
      units: { out_temp: 'degC', wind_speed: 'km/h', aqi_pm25: 'aqi' },
      labels: { out_temp: '°C', wind_speed: 'km/h', aqi_pm25: 'aqi' }
    });
  });

  it('gives a station with no reading no weather and no position when it has none', () => {
    const bare = create(StationSchema, { id: 2n, name: 'Shed', status: StationStatus.OFFLINE });
    const [s] = toPortalStations([bare], [], {});
    expect(s).toMatchObject({ id: 2, latitude: null, longitude: null, status: 'offline', lastUpdate: null, weather: null, website: null });
  });
});
