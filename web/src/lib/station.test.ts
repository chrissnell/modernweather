import { create } from '@bufbuild/protobuf';
import { timestampFromMs } from '@bufbuild/protobuf/wkt';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  HistorySchema,
  ReadingSchema,
  RolesSchema,
  SeriesSchema,
  SiteSchema,
  type Reading
} from '../gen/data_v2_pb';
import { Unit, ValuesSchema } from '../gen/data_v2_values_pb';

const MINUTE = 60_000;

const api = vi.hoisted(() => ({
  getSite: vi.fn(),
  getHistory: vi.fn(),
  getForecast: vi.fn(),
  getAlerts: vi.fn(),
  getAlmanac: vi.fn(),
  watchReadings: vi.fn()
}));
vi.mock('./api', () => ({ api }));

const { knownZone, station } = await import('./station.svelte');

function reading(at: number, speed: number, dir: number): Reading {
  return create(ReadingSchema, {
    station: 1n,
    time: timestampFromMs(at),
    units: { wind_speed: Unit.MPH, wind_dir: Unit.DEG },
    values: create(ValuesSchema, { windSpeed: speed, windDir: dir })
  });
}

/** A watch fed by `push`, ending when its signal aborts. */
function feed() {
  const queue: Reading[] = [];
  let wake: (() => void) | undefined;
  const push = (r: Reading) => {
    queue.push(r);
    wake?.();
  };
  api.watchReadings.mockImplementation(async function* (_req: unknown, opts: { signal: AbortSignal }) {
    while (!opts.signal.aborted) {
      while (queue.length) yield queue.shift()!;
      await new Promise<void>((r) => {
        wake = r;
        opts.signal.addEventListener('abort', () => r(), { once: true });
      });
    }
  });
  return push;
}

const windHistory = (from: number) =>
  create(HistorySchema, {
    units: { wind_speed: Unit.MPH },
    time: [timestampFromMs(from)],
    series: {
      wind_speed: create(SeriesSchema, { mean: [10] }),
      wind_dir: create(SeriesSchema, { circularMean: [90] })
    }
  });

describe('knownZone', () => {
  it('keeps a zone the browser knows and drops one it does not', () => {
    expect(knownZone('America/Denver')).toBe('America/Denver');
    expect(knownZone('Mars/Olympus')).toBeUndefined();
    expect(knownZone('')).toBeUndefined();
    expect(knownZone(undefined)).toBeUndefined();
  });
});

describe('station wind rose', () => {
  let ctrl: AbortController;

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] });
    ctrl = new AbortController();
    api.getSite.mockResolvedValue(
      create(SiteSchema, { timezone: 'Mars/Olympus', stations: create(RolesSchema, { weather: 1n }) })
    );
    api.getForecast.mockResolvedValue({});
    api.getAlerts.mockResolvedValue({ alerts: [] });
    api.getAlmanac.mockResolvedValue({});
  });

  afterEach(() => {
    ctrl.abort();
    vi.useRealTimers();
    vi.clearAllMocks();
  });

  it('shows the live rose when the history backfill fails, and refills after a gap', async () => {
    const t0 = Date.UTC(2026, 11, 21, 12);
    vi.setSystemTime(t0);
    api.getHistory.mockRejectedValueOnce(new Error('history down'));
    const push = feed();
    void station.start(ctrl.signal);

    await vi.waitFor(() => expect(api.getHistory).toHaveBeenCalledTimes(1));
    expect(station.timeZone).toBeUndefined();

    push(reading(t0, 10, 0));
    await vi.waitFor(() => expect(station.rose?.[0]).toBe(1));

    // Ten minutes without a reading (a sleep), then one more: the hole is filled from history.
    const t1 = t0 + 10 * MINUTE;
    vi.setSystemTime(t1);
    api.getHistory.mockResolvedValueOnce(windHistory(t0 + 5 * MINUTE));
    push(reading(t1, 10, 0));
    await vi.waitFor(() => expect(api.getHistory).toHaveBeenCalledTimes(2));
    // East (bin 4) now has a share from the five history minutes.
    await vi.waitFor(() => expect(station.rose?.[4]).toBeGreaterThan(0));
  });
});
