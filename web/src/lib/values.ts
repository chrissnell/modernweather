import { timestampMs } from '@bufbuild/protobuf/wkt';
import type { Reading } from '../gen/data_v2_pb';
import type { Unit } from '../gen/data_v2_values_pb';

/** The API names metrics in snake_case; the generated `Values` fields are camelCase. */
export function camel(metric: string): string {
  return metric.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase());
}

/** One metric of a reading, with the unit it arrived in. */
export function value(r: Reading | undefined, metric: string): { v: number | undefined; unit: Unit | undefined } {
  const values = r?.values as Record<string, unknown> | undefined;
  const v = values?.[camel(metric)];
  return { v: typeof v === 'number' ? v : undefined, unit: r?.units[metric] };
}

export function num(r: Reading | undefined, metric: string): number | undefined {
  return value(r, metric).v;
}

export function readingTime(r: Reading | undefined): number | undefined {
  return r?.time ? timestampMs(r.time) : undefined;
}
