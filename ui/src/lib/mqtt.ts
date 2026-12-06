import type { Schemas } from '$lib/api/client';
import { mqtt as copy } from './copy';

export const DEFAULT_PORT = 1883;
export const DEFAULT_TLS_PORT = 8883;
export const DEFAULT_INTERVAL = 30;
export const MIN_INTERVAL = 5;
export const DEFAULT_STALE_AFTER = 300;

export interface MqttForm {
  enabled: boolean;
  host: string;
  port: string;
  tls: boolean;
  username: string;
  password: string;
  interval: string;
  staleAfter: string;
  allStations: boolean;
  stations: string[];
  topicPrefix: string;
  discoveryPrefix: string;
}

export function emptyForm(): MqttForm {
  return {
    enabled: true,
    host: '',
    port: String(DEFAULT_PORT),
    tls: false,
    username: '',
    password: '',
    interval: String(DEFAULT_INTERVAL),
    staleAfter: String(DEFAULT_STALE_AFTER),
    allStations: true,
    stations: [],
    topicPrefix: '',
    discoveryPrefix: ''
  };
}

export function fromView(view: Schemas['MqttView'] | undefined | null): MqttForm {
  if (!view) return emptyForm();
  return {
    enabled: view.enabled,
    host: view.host,
    port: String(view.port ?? (view.tls ? DEFAULT_TLS_PORT : DEFAULT_PORT)),
    tls: view.tls,
    username: view.username ?? '',
    password: '',
    interval: String(view.interval_seconds ?? DEFAULT_INTERVAL),
    staleAfter: String(view.stale_after_seconds ?? DEFAULT_STALE_AFTER),
    allStations: view.all_stations,
    stations: [...view.stations],
    topicPrefix: view.topic_prefix ?? '',
    discoveryPrefix: view.discovery_prefix ?? ''
  };
}

/** The box's text. A number box can hand over a number or null instead of a string. */
function boxText(value: unknown): string {
  return String(value ?? '').trim();
}

/** A number, or null when the box is empty or holds the default. */
function numberOrNull(text: string, fallback: number): number | null {
  const t = boxText(text);
  if (t === '') return null;
  const n = Number(t);
  return n === fallback ? null : n;
}

function textOrNull(text: string): string | null {
  const t = boxText(text);
  return t === '' ? null : t;
}

export function toInput(f: MqttForm): Schemas['MqttInput'] {
  return {
    enabled: f.enabled,
    host: f.host.trim(),
    port: numberOrNull(f.port, f.tls ? DEFAULT_TLS_PORT : DEFAULT_PORT),
    tls: f.tls,
    username: textOrNull(f.username),
    // No response ever returns the stored password, so an empty box means "keep it".
    password: f.password === '' ? null : f.password,
    interval_seconds: numberOrNull(f.interval, DEFAULT_INTERVAL),
    stale_after_seconds: numberOrNull(f.staleAfter, DEFAULT_STALE_AFTER),
    all_stations: f.allStations,
    stations: f.allStations ? [] : f.stations,
    topic_prefix: textOrNull(f.topicPrefix),
    discovery_prefix: textOrNull(f.discoveryPrefix)
  };
}

/** The port to show after the secure-connection switch changes. */
export function portAfterTlsChange(port: string, tls: boolean): string {
  const t = boxText(port);
  if (t === '' || t === String(DEFAULT_PORT) || t === String(DEFAULT_TLS_PORT)) {
    return String(tls ? DEFAULT_TLS_PORT : DEFAULT_PORT);
  }
  return t;
}

export function intervalProblem(interval: string): string | undefined {
  const t = boxText(interval);
  if (t === '') return undefined;
  const n = Number(t);
  return Number.isFinite(n) && n < MIN_INTERVAL ? copy.intervalTooShort(MIN_INTERVAL) : undefined;
}

export type Tone = 'success' | 'warning' | 'danger' | 'neutral';

export function tone(light: string): Tone {
  switch (light) {
    case 'green':
      return 'success';
    case 'amber':
      return 'warning';
    case 'red':
      return 'danger';
    default:
      return 'neutral';
  }
}
