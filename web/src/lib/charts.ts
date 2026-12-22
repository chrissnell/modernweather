import { create } from '@bufbuild/protobuf';
import { timestampMs } from '@bufbuild/protobuf/wkt';
import { StepSchema, StepUnit, type History, type Step } from '../gen/data_v2_pb';

export type Range = '24h' | '72h' | '7d' | '30d' | '1y';

export const RANGES: readonly { value: Range; text: string; step: () => Step }[] = [
  { value: '24h', text: '24 hours', step: () => create(StepSchema, { count: 24, unit: StepUnit.HOUR }) },
  { value: '72h', text: '72 hours', step: () => create(StepSchema, { count: 72, unit: StepUnit.HOUR }) },
  { value: '7d', text: '7 days', step: () => create(StepSchema, { count: 7, unit: StepUnit.DAY }) },
  { value: '30d', text: '30 days', step: () => create(StepSchema, { count: 30, unit: StepUnit.DAY }) },
  { value: '1y', text: '1 year', step: () => create(StepSchema, { count: 365, unit: StepUnit.DAY }) }
];

export type Source = 'weather' | 'snow' | 'air';

/** What each station's charts read, named so the server does not guess. */
export const METRICS: Record<Source, string[]> = {
  weather: [
    'out_temp', 'feels_like', 'dew_point', 'out_humidity', 'barometer', 'wind_speed', 'wind_dir',
    'rain_incremental', 'solar_watts', 'potential_solar_watts', 'station_battery_voltage'
  ],
  snow: ['snow_depth', 'snow_depth_corrected'],
  air: ['pm25', 'extra_float2', 'co2', 'extra_float3', 'extra_float4']
};

export type Aggregate = 'mean' | 'total' | 'circularMean';

export interface Line {
  metric: string;
  aggregate: Aggregate;
  label: string;
  /** A CSS custom property holding the colour. */
  color: string;
  dash?: number[];
}

export interface Threshold {
  value: number;
  label: string;
  color: string;
}

export interface ChartSpec {
  key: string;
  title: string;
  source: Source;
  kind: 'line' | 'bars' | 'arrows';
  lines: Line[];
  thresholds?: Threshold[];
  /** Decimal places in the tooltip. */
  places: number;
}

const good = { color: '--good' };
const fair = { color: '--fair' };
const bad = { color: '--bad' };

/** Every chart the old page drew, in its order. */
export const CHARTS: readonly ChartSpec[] = [
  {
    key: 'temperature', title: 'Temperature', source: 'weather', kind: 'line', places: 1,
    lines: [
      { metric: 'out_temp', aggregate: 'mean', label: 'Temperature', color: '--chart-temperature' },
      { metric: 'feels_like', aggregate: 'mean', label: 'Feels like', color: '--chart-feels', dash: [6, 4] },
      { metric: 'dew_point', aggregate: 'mean', label: 'Dew point', color: '--chart-dew', dash: [2, 4] }
    ]
  },
  {
    key: 'wind', title: 'Wind speed', source: 'weather', kind: 'line', places: 1,
    lines: [{ metric: 'wind_speed', aggregate: 'mean', label: 'Wind speed', color: '--chart-wind' }]
  },
  {
    key: 'direction', title: 'Wind direction', source: 'weather', kind: 'arrows', places: 0,
    lines: [
      { metric: 'wind_dir', aggregate: 'circularMean', label: 'Direction', color: '--chart-wind' },
      { metric: 'wind_speed', aggregate: 'mean', label: 'Speed', color: '--chart-wind' }
    ]
  },
  {
    key: 'humidity', title: 'Humidity', source: 'weather', kind: 'line', places: 1,
    lines: [{ metric: 'out_humidity', aggregate: 'mean', label: 'Humidity', color: '--chart-humidity' }]
  },
  {
    key: 'barometer', title: 'Barometer', source: 'weather', kind: 'line', places: 2,
    lines: [{ metric: 'barometer', aggregate: 'mean', label: 'Barometer', color: '--chart-pressure' }]
  },
  {
    key: 'rain', title: 'Rainfall', source: 'weather', kind: 'bars', places: 2,
    lines: [{ metric: 'rain_incremental', aggregate: 'total', label: 'Rainfall', color: '--chart-rain' }]
  },
  {
    key: 'solar', title: 'Solar', source: 'weather', kind: 'line', places: 0,
    lines: [
      { metric: 'solar_watts', aggregate: 'mean', label: 'Solar', color: '--chart-feels' },
      { metric: 'potential_solar_watts', aggregate: 'mean', label: 'Clear-sky solar', color: '--secondary', dash: [4, 4] }
    ]
  },
  {
    key: 'battery', title: 'Station battery', source: 'weather', kind: 'line', places: 2,
    lines: [{ metric: 'station_battery_voltage', aggregate: 'mean', label: 'Battery', color: '--chart-humidity' }]
  },
  {
    key: 'snow', title: 'Snow depth', source: 'snow', kind: 'line', places: 1,
    lines: [
      { metric: 'snow_depth', aggregate: 'mean', label: 'Measured depth', color: '--chart-humidity' },
      { metric: 'snow_depth_corrected', aggregate: 'mean', label: 'Estimated depth (dips removed)', color: '--chart-snow', dash: [2, 4] }
    ]
  },
  {
    key: 'pm25', title: 'PM2.5', source: 'air', kind: 'line', places: 1,
    lines: [{ metric: 'pm25', aggregate: 'mean', label: 'PM2.5', color: '--chart-wind' }],
    thresholds: [
      { value: 12, label: 'Good', ...good },
      { value: 35, label: 'Moderate', ...fair },
      { value: 55, label: 'Unhealthy', ...bad }
    ]
  },
  {
    key: 'pm10', title: 'PM10', source: 'air', kind: 'line', places: 1,
    lines: [{ metric: 'extra_float2', aggregate: 'mean', label: 'PM10', color: '--chart-wind' }],
    thresholds: [
      { value: 54, label: 'Good', ...good },
      { value: 154, label: 'Moderate', ...fair }
    ]
  },
  {
    key: 'co2', title: 'CO₂', source: 'air', kind: 'line', places: 0,
    lines: [{ metric: 'co2', aggregate: 'mean', label: 'CO₂', color: '--chart-wind' }],
    thresholds: [
      { value: 800, label: 'Good', ...good },
      { value: 1000, label: 'Fair', ...fair },
      { value: 1500, label: 'Poor', ...fair }
    ]
  },
  {
    key: 'tvoc', title: 'TVOC index', source: 'air', kind: 'line', places: 0,
    lines: [{ metric: 'extra_float3', aggregate: 'mean', label: 'TVOC index', color: '--chart-wind' }],
    thresholds: [
      { value: 100, label: 'Excellent', ...good },
      { value: 200, label: 'Good', ...fair },
      { value: 300, label: 'Fair', ...fair },
      { value: 400, label: 'Poor', ...bad }
    ]
  },
  {
    key: 'nox', title: 'NOx index', source: 'air', kind: 'line', places: 0,
    lines: [{ metric: 'extra_float4', aggregate: 'mean', label: 'NOx index', color: '--chart-wind' }],
    thresholds: [
      { value: 20, label: 'Excellent', ...good },
      { value: 50, label: 'Good', ...fair },
      { value: 100, label: 'Fair', ...fair },
      { value: 200, label: 'Poor', ...bad }
    ]
  }
];

/** Seconds since the epoch for each bucket, as uPlot takes them. */
export function times(h: History): number[] {
  return h.time.map((t) => timestampMs(t) / 1000);
}

/** One metric's aggregate with gaps as null, or undefined when the history lacks it. */
export function column(h: History, metric: string, aggregate: Aggregate): (number | null)[] | undefined {
  const s = h.series[metric];
  if (!s) return undefined;
  const values = s[aggregate];
  if (values.length === 0) return undefined;
  const missing = new Set(s.missing);
  return values.map((v, i) => (missing.has(i) ? null : v));
}

/** A chart's data in uPlot's shape, or undefined when its first line has nothing to draw. */
export function chartData(spec: ChartSpec, h: History | undefined): (number | null)[][] | undefined {
  if (!h) return undefined;
  const first = column(h, spec.lines[0]!.metric, spec.lines[0]!.aggregate);
  if (!first || first.every((v) => v === null)) return undefined;
  const cols = spec.lines.map((l) => {
    const c = column(h, l.metric, l.aggregate) ?? first.map(() => null);
    // The estimated snow depth is drawn only where the correction found something.
    return l.metric === 'snow_depth_corrected' ? c.map((v) => (v !== null && v > 0 ? v : null)) : c;
  });
  return [times(h), ...cols];
}
