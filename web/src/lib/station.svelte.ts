import { create } from '@bufbuild/protobuf';
import { timestampMs } from '@bufbuild/protobuf/wkt';
import {
  ForecastSpan,
  StepSchema,
  StepUnit,
  type Alert,
  type Almanac,
  type Forecast,
  type Reading,
  type Site
} from '../gen/data_v2_pb';
import type { Unit } from '../gen/data_v2_values_pb';
import { api } from './api';
import { watchForever } from './live';
import { toUS } from './units';
import { num } from './values';
import { MAX_SAMPLE_SPAN_MS, WindRose } from './wind/rose';
import { WindScale } from './wind/scale';

/** How often each slower part is fetched again while the page is visible. */
const REFRESH = { forecast: 15 * 60_000, alerts: 60_000, almanac: 5 * 60_000 };

/** A reading older than this marks the station stale rather than live. */
export const STALE_AFTER_MS = 5 * 60_000;

/** A wind gap longer than one sample can stand for is filled from history. */
const REFILL_AFTER_MS = MAX_SAMPLE_SPAN_MS;

/** The zone if this browser knows it, so a zone it cannot format falls back to its own. */
export function knownZone(tz: string | undefined): string | undefined {
  if (!tz) return undefined;
  try {
    new Intl.DateTimeFormat('en-US', { timeZone: tz });
    return tz;
  } catch {
    return undefined;
  }
}

/** Everything the page shows, kept current: readings by stream, the rest by polling. */
class Station {
  site = $state<Site>();
  primary = $state<Reading>();
  snow = $state<Reading>();
  air = $state<Reading>();
  daily = $state<Forecast>();
  hourly = $state<Forecast>();
  alerts = $state<Alert[]>([]);
  almanac = $state<Almanac>();
  /** The last hour's 16 shares, or undefined until the backfill arrives. */
  rose = $state<number[]>();
  windScale = $state(40);
  /** Whether a live stream is open now. */
  connected = $state(false);
  /** When the page last heard a reading, by its own clock. */
  heard = $state<number>();
  /** Ticks every second, for "4s ago". */
  now = $state(Date.now());
  /** Why the page could not load, in words for a person. */
  failure = $state<string>();

  #rose = new WindRose([], Date.now());
  #scale?: WindScale;
  #roseUnit?: Unit;
  /** When the weather station's last reading arrived, by the page's clock. */
  #windHeard?: number;
  #filling?: Promise<void>;
  #signal?: AbortSignal;

  get roles() {
    const s = this.site?.stations;
    return { weather: s?.weather, snow: s?.snow, air: s?.airQuality };
  }

  timeZone = $derived(knownZone(this.site?.timezone));

  async start(signal: AbortSignal): Promise<void> {
    this.#signal = signal;
    const tick = setInterval(() => {
      this.now = Date.now();
      if (this.rose) this.rose = this.#rose.shares(this.now);
      if (this.#scale) this.windScale = this.#scale.max;
    }, 1000);
    signal.addEventListener('abort', () => clearInterval(tick));

    try {
      this.site = await api.getSite({}, { signal });
    } catch (e) {
      this.failure = explain(e);
      return;
    }
    const { weather, snow, air } = this.roles;
    const ids = [weather, snow, air].filter((id): id is bigint => id !== undefined);

    if (weather !== undefined) {
      void this.#refillWind(weather);
      this.#every(REFRESH.forecast, signal, () => this.#forecasts(weather, signal));
      this.#every(REFRESH.alerts, signal, async () => {
        this.alerts = (await api.getAlerts({ station: weather }, { signal })).alerts;
      });
      this.#every(REFRESH.almanac, signal, async () => {
        this.almanac = await api.getAlmanac({ station: weather }, { signal });
      });
    }
    if (ids.length === 0) return;

    await watchForever(
      (s) => api.watchReadings({ stations: ids }, { signal: s }),
      {
        reading: (r) => this.#arrived(r),
        connected: (open) => (this.connected = open)
      },
      signal
    );
  }

  #arrived(r: Reading): void {
    this.heard = Date.now();
    const { weather, snow, air } = this.roles;
    if (r.station === weather) {
      this.primary = r;
      // A sleep or a dropped connection leaves a hole in the last hour that the stream's
      // catch-up reading cannot fill.
      if (this.#windHeard !== undefined && this.heard - this.#windHeard > REFILL_AFTER_MS) void this.#refillWind(r.station);
      this.#windHeard = this.heard;
      this.#wind(r);
    }
    if (r.station === snow) this.snow = r;
    if (r.station === air) this.air = r;
  }

  #wind(r: Reading): void {
    const speed = num(r, 'wind_speed');
    const dir = num(r, 'wind_dir');
    const unit = r.units['wind_speed'];
    this.#scale ??= new WindScale(unit);
    if (speed !== undefined) this.windScale = this.#scale.record(speed, num(r, 'wind_gust'));
    if (speed !== undefined && dir !== undefined && r.time) {
      const now = Date.now();
      this.#rose.append({ time: timestampMs(r.time), degrees: dir, mph: toUS(speed, unit) }, now);
      if (this.rose) this.rose = this.#rose.shares(now);
    }
    this.#roseUnit = unit;
  }

  /** Fills the rose from history, one fill at a time; it is drawn once the first is done. */
  #refillWind(station: bigint): Promise<void> {
    const signal = this.#signal;
    if (!signal) return Promise.resolve();
    this.#filling ??= this.#backfillWind(station, signal).finally(() => {
      this.#filling = undefined;
      // Without history (it failed) the rose still shows what the stream has brought.
      if (!signal.aborted) this.rose = this.#rose.shares(Date.now());
    });
    return this.#filling;
  }

  /** The last hour of wind at one-minute steps, so the rose is full from the first paint. */
  async #backfillWind(station: bigint, signal: AbortSignal): Promise<void> {
    try {
      const h = await api.getHistory(
        {
          station,
          range: create(StepSchema, { count: 1, unit: StepUnit.HOUR }),
          step: create(StepSchema, { count: 1, unit: StepUnit.MINUTE }),
          metrics: ['wind_speed', 'wind_dir']
        },
        { signal }
      );
      const speed = h.series['wind_speed'];
      const dir = h.series['wind_dir'];
      const speedUnit = h.units['wind_speed'] ?? this.#roseUnit;
      const missing = new Set([...(speed?.missing ?? []), ...(dir?.missing ?? [])]);
      const directions = dir?.circularMean.length ? dir.circularMean : (dir?.mean ?? []);
      const now = Date.now();
      h.time.forEach((t, i) => {
        const s = speed?.mean[i];
        const d = directions[i];
        if (missing.has(i) || s === undefined || d === undefined) return;
        this.#rose.append({ time: timestampMs(t), degrees: d, mph: toUS(s, speedUnit) }, now);
      });
    } catch (e) {
      if (!signal.aborted) console.warn('wind history', e);
    }
  }

  async #forecasts(station: bigint, signal: AbortSignal): Promise<void> {
    const [daily, hourly] = await Promise.allSettled([
      api.getForecast({ station, span: ForecastSpan.DAILY }, { signal }),
      api.getForecast({ station, span: ForecastSpan.HOURLY }, { signal })
    ]);
    if (daily.status === 'fulfilled') this.daily = daily.value;
    if (hourly.status === 'fulfilled') this.hourly = hourly.value;
  }

  /** Runs `job` now and every `ms` while the page is visible; one failure waits for the next. */
  #every(ms: number, signal: AbortSignal, job: () => Promise<void>): void {
    let last = 0;
    const run = async () => {
      if (signal.aborted || document.hidden) return;
      last = Date.now();
      try {
        await job();
      } catch (e) {
        if (!signal.aborted) console.warn(e);
      }
    };
    void run();
    const t = setInterval(run, ms);
    const visible = () => {
      if (!document.hidden && Date.now() - last >= ms) void run();
    };
    document.addEventListener('visibilitychange', visible);
    signal.addEventListener('abort', () => {
      clearInterval(t);
      document.removeEventListener('visibilitychange', visible);
    });
  }
}

// The visitor gets a plain sentence; the details go to the console for whoever runs the site.
function explain(e: unknown): string {
  console.warn('site', e);
  return 'The weather station could not be reached.';
}

export const station = new Station();
