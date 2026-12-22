import { Code, ConnectError } from '@connectrpc/connect';
import { create } from '@bufbuild/protobuf';
import { describe, expect, it } from 'vitest';
import { ReadingSchema, type Reading } from '../gen/data_v2_pb';
import { FIRST_DELAY, MAX_DELAY, jittered, nextDelay, watchForever, type Watch } from './live';

const reading = (station: bigint) => create(ReadingSchema, { station });

describe('backoff', () => {
  it('doubles from one second to thirty and stays there', () => {
    const seen = [FIRST_DELAY];
    while (seen.length < 8) seen.push(nextDelay(seen.at(-1)!));
    expect(seen).toEqual([1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000]);
    expect(MAX_DELAY).toBe(30000);
  });

  it('waits between half the delay and all of it', () => {
    expect(jittered(8000, () => 0)).toBe(4000);
    expect(jittered(8000, () => 1)).toBe(8000);
  });
});

describe('watchForever', () => {
  /** A watch that plays `scripts` in turn: each is the readings to send, then how it ends. */
  function scripted(scripts: { send: Reading[]; end: 'ok' | 'fail' }[], stop: AbortController): Watch {
    let i = 0;
    return async function* () {
      const s = scripts[i++];
      if (!s) {
        stop.abort();
        return;
      }
      for (const r of s.send) yield r;
      if (s.end === 'fail') throw new ConnectError('gone', Code.Unavailable);
    };
  }

  it('watches again at once after a clean end and backs off after a failure', async () => {
    const stop = new AbortController();
    const got: bigint[] = [];
    const states: boolean[] = [];
    const sleeps: number[] = [];
    const watch = scripted(
      [
        { send: [reading(2n)], end: 'ok' },
        { send: [], end: 'fail' },
        { send: [], end: 'fail' },
        { send: [reading(3n)], end: 'fail' },
        { send: [], end: 'fail' }
      ],
      stop
    );
    await watchForever(
      watch,
      { reading: (r) => got.push(r.station), connected: (o) => states.push(o) },
      stop.signal,
      async (ms) => void sleeps.push(ms)
    );
    expect(got).toEqual([2n, 3n]);
    // 1 s, then 2 s; a message resets it, so the next failures wait 1 s, then 2 s.
    expect(sleeps.map((ms) => (ms < 500 ? 0 : ms < 1000 ? 1 : ms < 2000 ? 2 : 0))).toEqual([1, 2, 1, 2]);
    expect(states).toEqual([true, false, false, true, false, false]);
  });

  it('stops quietly when aborted mid-stream', async () => {
    const stop = new AbortController();
    const watch: Watch = async function* () {
      yield reading(2n);
      stop.abort();
      throw new ConnectError('aborted', Code.Canceled);
    };
    const got: bigint[] = [];
    await watchForever(watch, { reading: (r) => got.push(r.station), connected: () => {} }, stop.signal);
    expect(got).toEqual([2n]);
  });

  it('drops a watch that goes silent and watches again after a wait', async () => {
    const stop = new AbortController();
    const got: bigint[] = [];
    const states: boolean[] = [];
    const sleeps: number[] = [];
    let calls = 0;
    // The first watch sends one reading, then hangs until its signal aborts, as a dead
    // connection would; the second ends the test.
    const watch: Watch = async function* (signal) {
      calls++;
      if (calls > 1) {
        stop.abort();
        return;
      }
      yield reading(2n);
      await new Promise((_, reject) =>
        signal.addEventListener('abort', () => reject(new ConnectError('aborted', Code.Canceled)))
      );
    };
    await watchForever(
      watch,
      { reading: (r) => got.push(r.station), connected: (o) => states.push(o) },
      stop.signal,
      async (ms) => void sleeps.push(ms),
      20
    );
    expect(calls).toBe(2);
    expect(got).toEqual([2n]);
    expect(states).toEqual([true, false]);
    expect(sleeps).toHaveLength(1);
  });

  it('retries a cancel that the page did not ask for', async () => {
    const stop = new AbortController();
    let calls = 0;
    const watch: Watch = async function* () {
      calls++;
      if (calls > 1) {
        stop.abort();
        return;
      }
      yield* [];
      throw new ConnectError('cancelled upstream', Code.Canceled);
    };
    const sleeps: number[] = [];
    await watchForever(watch, { reading: () => {}, connected: () => {} }, stop.signal, async (ms) => void sleeps.push(ms));
    expect(calls).toBe(2);
    expect(sleeps).toHaveLength(1);
  });
});
