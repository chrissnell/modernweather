import type { Reading } from '../gen/data_v2_pb';

/** The first wait after a failed watch, doubled per failure up to {@link MAX_DELAY}. */
export const FIRST_DELAY = 1_000;
export const MAX_DELAY = 30_000;
/**
 * The server ends a watch cleanly after 90 s without a reading, so a watch silent for longer
 * is a dead connection the browser has not noticed (a network change, a sleep); it is dropped
 * and watched again.
 */
export const SILENT_LIMIT = 120_000;

/** A wait in [delay/2, delay], so a server restart is not met by every page at once. */
export function jittered(delay: number, random: () => number = Math.random): number {
  return delay / 2 + random() * (delay / 2);
}

export function nextDelay(delay: number): number {
  return Math.min(delay * 2, MAX_DELAY);
}

export type Watch = (signal: AbortSignal) => AsyncIterable<Reading>;

export interface LiveHooks {
  reading(r: Reading): void;
  /** `true` once a stream is open, `false` while waiting to try again. */
  connected(open: boolean): void;
}

/**
 * Watches until `signal` aborts. Every watch starts with each station's current reading, so
 * a reconnect fills the gap by itself. A stream the server ends cleanly (it does after 90 s
 * without a reading, before a proxy would cut it) is watched again at once; a failure, or a
 * watch silent past {@link SILENT_LIMIT}, waits with backoff, and a message received resets
 * the backoff.
 */
export async function watchForever(
  watch: Watch,
  hooks: LiveHooks,
  signal: AbortSignal,
  sleep: (ms: number, signal: AbortSignal) => Promise<void> = wait,
  silentLimit = SILENT_LIMIT
): Promise<void> {
  let delay = FIRST_DELAY;
  while (!signal.aborted) {
    let failed = false;
    const one = new AbortController();
    const stop = () => one.abort();
    signal.addEventListener('abort', stop);
    let silent = setTimeout(stop, silentLimit);
    try {
      for await (const r of watch(one.signal)) {
        clearTimeout(silent);
        silent = setTimeout(stop, silentLimit);
        hooks.connected(true);
        delay = FIRST_DELAY;
        hooks.reading(r);
      }
    } catch {
      // Only the page going away ends the loop; any other error, a cancel included, retries.
      failed = true;
    } finally {
      clearTimeout(silent);
      signal.removeEventListener('abort', stop);
    }
    if (signal.aborted) return;
    if (failed) {
      hooks.connected(false);
      await sleep(jittered(delay), signal);
      delay = nextDelay(delay);
    }
  }
}

function wait(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(t);
      signal.removeEventListener('abort', done);
      resolve();
    };
    const t = setTimeout(done, ms);
    signal.addEventListener('abort', done);
  });
}
