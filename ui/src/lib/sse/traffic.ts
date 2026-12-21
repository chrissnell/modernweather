import type { Schemas } from '../api/client';
import type { TrafficFrame } from './wire';

export type TrafficEntry = Schemas['TrafficEntry'];

/** The server keeps 500; the page keeps a little more, so a long watch is not cut short. */
export const TRAFFIC_CAP = 1_000;

/** Apply one `traffic` frame. Pure, and returns the same array when nothing changed. */
export function applyTraffic(rows: TrafficEntry[], frame: TrafficFrame): TrafficEntry[] {
  switch (frame.kind) {
    case 'snapshot':
      return frame.entries.slice(-TRAFFIC_CAP);
    case 'request': {
      // The server subscribes before it takes the snapshot, so a request in both arrives
      // twice. Rows are keyed by id, and a repeated key breaks the list: keep one. Not
      // only the last row -- a row is written when its response ends, so ids are not in order.
      const i = rows.findLastIndex((r) => r.id === frame.entry.id);
      if (i >= 0) {
        const next = rows.slice();
        next[i] = frame.entry;
        return next;
      }
      const next = [...rows, frame.entry];
      return next.length > TRAFFIC_CAP ? next.slice(next.length - TRAFFIC_CAP) : next;
    }
    case 'finished': {
      const i = rows.findLastIndex((r) => r.id === frame.id);
      if (i < 0) return rows;
      const next = rows.slice();
      next[i] = {
        ...rows[i],
        duration_ms: frame.duration_ms,
        grpc_status: frame.grpc_status ?? rows[i].grpc_status
      };
      return next;
    }
    case 'named': {
      if (!rows.some((r) => r.ip === frame.ip && r.host !== frame.host)) return rows;
      return rows.map((r) => (r.ip === frame.ip ? { ...r, host: frame.host } : r));
    }
  }
}

export type TrafficKind = TrafficEntry['kind'];

export interface TrafficFilter {
  readonly kinds: ReadonlySet<TrafficKind>;
  readonly search: string;
}

export function matchesTraffic(row: TrafficEntry, filter: TrafficFilter): boolean {
  if (!filter.kinds.has(row.kind)) return false;
  const q = filter.search.trim().toLowerCase();
  if (!q) return true;
  return [row.path, row.ip, row.host ?? '', row.user_agent ?? '', row.site ?? ''].some((s) =>
    s.toLowerCase().includes(q)
  );
}

/** Traffic-light tone for a row's result: green, amber, red, or neutral while open. */
export function tone(row: TrafficEntry): 'success' | 'warning' | 'danger' | 'neutral' {
  if (row.duration_ms == null) return 'neutral';
  if (row.grpc_status != null && row.grpc_status !== 0) return 'danger';
  if (row.status >= 500) return 'danger';
  if (row.status >= 400) return 'warning';
  return 'success';
}
