import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const post = vi.hoisted(() => vi.fn(async () => ({ data: { channels: [] }, error: undefined })));
vi.mock('../../src/lib/api/client', () => ({ api: { POST: post } }));

import { Stream } from '../../src/lib/sse/stream.svelte';

/** Just enough of `EventSource` to see which connections the stream opens and drive them. */
class FakeSource {
  static all: FakeSource[] = [];
  readonly url: URL;
  closed = false;
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  #listeners = new Map<string, ((e: MessageEvent) => void)[]>();

  constructor(url: string) {
    this.url = new URL(url, 'http://localhost');
    FakeSource.all.push(this);
  }

  addEventListener(type: string, fn: (e: MessageEvent) => void): void {
    this.#listeners.set(type, [...(this.#listeners.get(type) ?? []), fn]);
  }

  close(): void {
    this.closed = true;
  }

  emit(type: string, data: unknown, lastEventId = ''): void {
    const e = { data: JSON.stringify(data), lastEventId } as MessageEvent;
    for (const fn of this.#listeners.get(type) ?? []) fn(e);
  }

  /** The prologue of a connection: hello, then the server's boundary. */
  greet(id: string): void {
    this.onopen?.();
    this.emit('hello', { stream_id: id, generation: 1 });
    this.emit('caught_up', { kind: 'caught_up', ts: '2026-12-04T00:00:00Z' });
  }

  log(message: string, id: string): void {
    this.emit(
      'log',
      {
        ts: '2026-12-04T00:00:00Z',
        level: 'INFO',
        stream: 'app',
        target: 'mw_station::airgradient',
        spans: [],
        message,
        causes: [],
        fields: []
      },
      id
    );
  }
}

const latest = () => FakeSource.all[FakeSource.all.length - 1];
const open = () => FakeSource.all.filter((s) => !s.closed);
const messages = (s: Stream) =>
  s.rows.flatMap((r) => (r.kind === 'entry' ? [r.entry.message] : []));

beforeEach(() => {
  vi.useFakeTimers();
  FakeSource.all = [];
  vi.stubGlobal('EventSource', FakeSource);
  post.mockClear();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

/** A stream on Home that has seen a live frame, so it holds a resume point. */
function onHome(): Stream {
  const s = new Stream();
  s.start(['components']);
  latest().greet('a');
  latest().emit('component', { kind: 'snapshot', components: [], generation: 1 }, '9');
  expect(s.state.lastEventId).toBe('9');
  return s;
}

describe('arriving on the activity view', () => {
  it('replaces the connection with one that asks for a backfill', async () => {
    const s = onHome();
    const home = latest();
    await s.setChannels(['components', 'logs']);
    expect(home.closed).toBe(true);
    expect(open()).toHaveLength(1);
    expect(latest().url.searchParams.get('channels')).toBe('components,logs');
    expect(latest().url.searchParams.has('last_event_id')).toBe(false);
    expect(post).not.toHaveBeenCalled();
    s.stop();
  });

  it('still asks for a backfill when the first attempt fails', async () => {
    const s = onHome();
    await s.setChannels(['components', 'logs']);
    latest().onerror?.();
    vi.runOnlyPendingTimers();
    expect(open()).toHaveLength(1);
    expect(latest().url.searchParams.has('last_event_id')).toBe(false);
    s.stop();
  });

  it('does not keep rows a retried backfill would repeat', async () => {
    const s = onHome();
    await s.setChannels(['components', 'logs']);
    latest().onopen?.();
    latest().log('from the ring', '');
    latest().onerror?.();
    vi.runOnlyPendingTimers();
    latest().greet('c');
    latest().log('from the ring', '');
    expect(messages(s)).toEqual(['from the ring']);
    s.stop();
  });

  it('cancels a pending retry, so the new connection is not reported as connecting', async () => {
    const s = onHome();
    latest().onerror?.();
    expect(s.state.phase).toBe('reconnecting');
    await s.setChannels(['components', 'logs']);
    latest().greet('b');
    expect(s.state.phase).toBe('live');
    // Past the longest backoff step; `runAllTimers` would spin on the clock interval.
    vi.advanceTimersByTime(60_000);
    expect(s.state.phase).toBe('live');
    expect(open()).toHaveLength(1);
    s.stop();
  });
});

describe('leaving the activity view', () => {
  it('changes channels in-stream rather than reconnecting', async () => {
    const s = new Stream();
    s.start(['components', 'logs']);
    latest().greet('a');
    const activity = latest();
    await s.setChannels(['components']);
    expect(activity.closed).toBe(false);
    expect(FakeSource.all).toHaveLength(1);
    expect(post).toHaveBeenCalledWith('/api/v1/events/{stream_id}/channels', {
      params: { path: { stream_id: 'a' } },
      body: { channels: ['components'] }
    });
    s.stop();
  });
});
