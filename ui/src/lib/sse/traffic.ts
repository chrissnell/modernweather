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
  /** Who sent it; a request with no User-Agent counts as `other`. */
  readonly clients: ReadonlySet<ClientKind>;
  readonly search: string;
}

export function matchesTraffic(row: TrafficEntry, filter: TrafficFilter): boolean {
  if (!filter.kinds.has(row.kind)) return false;
  if (!filter.clients.has(client(row.user_agent)?.kind ?? 'other')) return false;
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

export type ClientKind = 'browser' | 'app' | 'bot' | 'other';

export interface Client {
  kind: ClientKind;
  /** Short words for the row, e.g. "Safari, iPhone" or "SuncrestWeather 1.10.0 (build 4)". */
  name: string;
  /** The app's version and build, when `kind` is `app`. */
  version?: string;
  build?: string;
}

// The iOS and watch apps send one token, "Name/version.build" (ClientIdentity.swift in
// RemoteWeather-iOS), on REST and gRPC alike: a single word and a four-part number.
const APP = /^([A-Za-z][A-Za-z0-9]*)\/(\d+\.\d+\.\d+)\.(\d+)$/;
const BOT = /([A-Za-z][\w-]*(?:bot|crawler|spider|crawl))\b/i;
const BROWSERS: [RegExp, string][] = [
  [/\bEdgi?A?\//, 'Edge'],
  [/\b(?:OPR|Opera)\//, 'Opera'],
  [/\b(?:Firefox|FxiOS)\//, 'Firefox'],
  [/\bSamsungBrowser\//, 'Samsung Internet'],
  [/\b(?:Chrome|CriOS)\//, 'Chrome'],
  [/\bVersion\/[\d.]+.*\bSafari\//, 'Safari']
];
const DEVICES: [RegExp, string][] = [
  [/\biPhone\b/, 'iPhone'],
  [/\biPad\b/, 'iPad'],
  [/\bAndroid\b/, 'Android'],
  [/\bCrOS\b/, 'ChromeOS'],
  [/\bWindows\b/, 'Windows'],
  [/\bMacintosh\b/, 'Mac'],
  [/\bLinux\b/, 'Linux']
];

/** Who sent a request, read from its User-Agent. `null` when it sent none. */
export function client(userAgent: string | null | undefined): Client | null {
  const ua = userAgent?.trim();
  if (!ua) return null;
  const app = APP.exec(ua);
  if (app) {
    return { kind: 'app', name: app[1], version: app[2], build: app[3] };
  }
  const bot = BOT.exec(ua);
  if (bot) return { kind: 'bot', name: bot[1] };
  if (ua.startsWith('Mozilla/')) {
    const browser = BROWSERS.find(([re]) => re.test(ua))?.[1];
    const device = DEVICES.find(([re]) => re.test(ua))?.[1];
    if (browser || device) {
      return {
        kind: 'browser',
        name: [browser, device].filter(Boolean).join(', ')
      };
    }
  }
  // Anything else by its first word, e.g. "curl 8.5.0".
  const [word] = ua.split(/\s/, 1);
  const slash = word.indexOf('/');
  return {
    kind: 'other',
    name: slash > 0 ? `${word.slice(0, slash)} ${word.slice(slash + 1)}` : word
  };
}
