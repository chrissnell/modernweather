import { describe, expect, it } from 'vitest';
import {
  TRAFFIC_CAP,
  applyTraffic,
  matchesTraffic,
  client,
  tone,
  type TrafficEntry
} from '../../src/lib/sse/traffic';

function row(id: number, over: Partial<TrafficEntry> = {}): TrafficEntry {
  return {
    id,
    ts: '2026-12-21T14:02:11Z',
    ip: '198.51.100.7',
    kind: 'rest',
    method: 'GET',
    path: '/data/v2/site',
    status: 200,
    duration_ms: 4,
    ...over
  };
}

describe('applyTraffic', () => {
  it('a snapshot replaces what was held', () => {
    const next = applyTraffic([row(1)], { kind: 'snapshot', entries: [row(5), row(6)] });
    expect(next.map((r) => r.id)).toEqual([5, 6]);
  });

  it('a request appends, capped from the front', () => {
    let rows: TrafficEntry[] = [];
    for (let i = 1; i <= TRAFFIC_CAP + 3; i++) rows = applyTraffic(rows, { kind: 'request', entry: row(i) });
    expect(rows).toHaveLength(TRAFFIC_CAP);
    expect(rows[0].id).toBe(4);
  });

  it('a request already held is not added twice', () => {
    // The snapshot and the live tail overlap; ids arrive out of order.
    const held = [row(7), row(5)];
    const next = applyTraffic(held, { kind: 'request', entry: row(7, { status: 404 }) });
    expect(next.map((r) => r.id)).toEqual([7, 5]);
    expect(next[0].status).toBe(404);
  });

  it('a finish patches its row by id and keeps an earlier gRPC status', () => {
    const open = row(9, { kind: 'grpc', duration_ms: undefined, grpc_status: 5 });
    const next = applyTraffic([row(8), open], { kind: 'finished', id: 9, duration_ms: 1200 });
    expect(next[1].duration_ms).toBe(1200);
    expect(next[1].grpc_status).toBe(5);
    const held = [row(8)];
    expect(applyTraffic(held, { kind: 'finished', id: 99, duration_ms: 1 })).toBe(held);
  });

  it('a name lands on every row from that address', () => {
    const rows = [row(1), row(2, { ip: '203.0.113.9' }), row(3)];
    const next = applyTraffic(rows, { kind: 'named', ip: '198.51.100.7', host: 'wx-bot.example.net' });
    expect(next.map((r) => r.host)).toEqual(['wx-bot.example.net', undefined, 'wx-bot.example.net']);
    // Nothing to change returns the same array, so nothing re-renders.
    expect(applyTraffic(next, { kind: 'named', ip: '198.51.100.7', host: 'wx-bot.example.net' })).toBe(next);
  });
});

describe('matchesTraffic', () => {
  const all = new Set(['web', 'rest', 'grpc'] as const);
  const clients = new Set(['browser', 'app', 'bot', 'other'] as const);
  it('filters by type', () => {
    expect(matchesTraffic(row(1), { kinds: new Set(['web']), clients, search: '' })).toBe(false);
    expect(matchesTraffic(row(1), { kinds: all, clients, search: '' })).toBe(true);
  });
  it('filters by client, counting a missing User-Agent as other', () => {
    const app = row(1, { user_agent: 'SuncrestWeather/1.10.0.4' });
    expect(matchesTraffic(app, { kinds: all, clients: new Set(['app']), search: '' })).toBe(true);
    expect(matchesTraffic(app, { kinds: all, clients: new Set(['browser']), search: '' })).toBe(
      false
    );
    const none = row(2, { user_agent: undefined });
    expect(matchesTraffic(none, { kinds: all, clients: new Set(['other']), search: '' })).toBe(
      true
    );
  });
  it('searches path, address and name, ignoring case', () => {
    const r = row(1, { host: 'Crawl-66.googlebot.com' });
    expect(matchesTraffic(r, { kinds: all, clients, search: 'googlebot' })).toBe(true);
    expect(matchesTraffic(r, { kinds: all, clients, search: '198.51' })).toBe(true);
    expect(matchesTraffic(r, { kinds: all, clients, search: '/DATA' })).toBe(true);
    expect(matchesTraffic(r, { kinds: all, clients, search: 'forecast' })).toBe(false);
  });
});

const SAFARI_IPHONE =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Mobile/15E148 Safari/604.1';
const EDGE_WINDOWS =
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0';
const FIREFOX_MAC =
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:133.0) Gecko/20100101 Firefox/133.0';
const GOOGLEBOT = 'Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)';

describe('client', () => {
  it('reads the app, its version and build', () => {
    expect(client('SuncrestWeather/1.10.0.4')).toEqual({
      kind: 'app',
      name: 'SuncrestWeather',
      version: '1.10.0',
      build: '4'
    });
  });
  it('names the browser and the device', () => {
    expect(client(SAFARI_IPHONE)).toEqual({ kind: 'browser', name: 'Safari, iPhone' });
    expect(client(EDGE_WINDOWS)).toEqual({ kind: 'browser', name: 'Edge, Windows' });
    expect(client(FIREFOX_MAC)).toEqual({ kind: 'browser', name: 'Firefox, Mac' });
  });
  it('tells bots from browsers, though they say Mozilla', () => {
    expect(client(GOOGLEBOT)).toEqual({ kind: 'bot', name: 'Googlebot' });
  });
  it('names anything else by its first word, and nothing by null', () => {
    expect(client('curl/8.5.0')).toEqual({ kind: 'other', name: 'curl 8.5.0' });
    expect(client('grpc-go/1.68.0')).toEqual({ kind: 'other', name: 'grpc-go 1.68.0' });
    expect(client('')).toBeNull();
    expect(client(undefined)).toBeNull();
  });
});

describe('tone', () => {
  it('is traffic-light by result, and neutral while open', () => {
    expect(tone(row(1))).toBe('success');
    expect(tone(row(1, { status: 404 }))).toBe('warning');
    expect(tone(row(1, { status: 503 }))).toBe('danger');
    expect(tone(row(1, { kind: 'grpc', grpc_status: 14 }))).toBe('danger');
    expect(tone(row(1, { duration_ms: undefined }))).toBe('neutral');
  });
});
