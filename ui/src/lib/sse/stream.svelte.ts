import { api } from '../api/client';
import type { Schemas } from '../api/client';
import { append, matches, type Row, type ViewFilter } from './buffer';
import { delayFor, initial, reduce, type StreamEvent, type StreamState } from './machine';
import { applyTraffic, type TrafficEntry } from './traffic';
import type { Channel, ComponentFrame, GapFrame, ReadingFrame, TrafficFrame } from './wire';

/**
 * The one live connection, and §5.6's "no page polls" as code.
 *
 * One `EventSource` for the whole application, several channels on it. §5.1's argument is
 * the operative one: HTTP/1.1 caps a browser at six connections per origin, and more
 * importantly one connection means **one** reconnect path, **one** backfill path and
 * **one** gap story rather than three that drift apart.
 *
 * `EventSource` reconnects by itself with its own un-tunable interval, which is not
 * §5.2's schedule. So the driver closes it on error and reconnects on its own backoff,
 * and because a manually-created `EventSource` does not send `Last-Event-ID`, the resume
 * point travels as `?last_event_id=`. The server accepts either, so a browser that
 * reconnects on its own behalf still resumes correctly.
 */
export class Stream {
  state = $state<StreamState>(initial);

  /** §2.3's component list, keyed for delta application. */
  components = $state<Schemas['ComponentView'][]>([]);
  generation = $state(0);

  /** Latest reading per station key, for the Home tiles and §0.7 step 3. */
  readings = $state<Record<string, ReadingFrame>>({});

  /** The capped log buffer (§6.3 gap G8). */
  rows = $state<Row[]>([]);

  /** `System → Traffic`'s rows, oldest first. Replaced by each open's snapshot. */
  traffic = $state<TrafficEntry[]>([]);

  /** Whether the daemon restarted under us -- §5.2: an intended restart is not an error. */
  sawRestart = $state(false);

  #source: EventSource | null = null;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #tick: ReturnType<typeof setInterval> | null = null;
  #channels: Channel[] = ['components'];
  #streamId: string | null = null;
  #stopped = false;
  #now = $state(Date.now());

  get now(): number {
    return this.#now;
  }

  /** The id the server assigned this connection, for the in-stream channel change. */
  get streamId(): string | null {
    return this.#streamId;
  }

  start(channels: Channel[]): void {
    this.#channels = channels;
    this.#stopped = false;
    // One interval for the whole application, driving the `Backoff` countdown and every
    // relative timestamp. §5.6's stated exception: this is rendering, not polling -- it
    // asks the server nothing.
    this.#tick ??= setInterval(() => (this.#now = Date.now()), 1_000);
    this.#open();
  }

  stop(): void {
    this.#stopped = true;
    this.#clearTimer();
    if (this.#tick) {
      clearInterval(this.#tick);
      this.#tick = null;
    }
    this.#source?.close();
    this.#source = null;
    this.#apply({ kind: 'stop' });
  }

  /**
   * §5.1: channel subscription is adjustable in-stream, so most route changes do not drop
   * and re-establish the connection. The exception is gaining `logs`: the ring's backfill
   * is only sent when a connection opens, so the activity view reconnects without
   * resuming, at the cost of a fresh components snapshot and a brief `backfilling` phase.
   * Gaining `traffic` reopens too, because its snapshot is also sent only on open; it may
   * resume, since traffic frames are never replayed.
   */
  async setChannels(channels: Channel[]): Promise<void> {
    const same =
      channels.length === this.#channels.length && channels.every((c) => this.#channels.includes(c));
    if (same) return;
    const addsLogs = channels.includes('logs') && !this.#channels.includes('logs');
    const addsTraffic = channels.includes('traffic') && !this.#channels.includes('traffic');
    this.#channels = channels;
    if (addsLogs) {
      this.#apply({ kind: 'forget' });
      this.#reopen();
      return;
    }
    if (addsTraffic) {
      this.#reopen();
      return;
    }
    if (!this.#streamId) {
      this.#reopen();
      return;
    }
    const result = await api.POST('/api/v1/events/{stream_id}/channels', {
      params: { path: { stream_id: this.#streamId } },
      body: { channels }
    });
    // A server that does not know this connection any more (it restarted, or the
    // connection was reaped) is not an error worth showing: re-open with the new channel
    // set, which is what the operator asked for either way.
    if (result.error) this.#reopen();
  }

  retryNow(): void {
    this.#clearTimer();
    this.#apply({ kind: 'retry_now' });
    this.#open();
  }

  clearRows(): void {
    this.rows = [];
  }

  visible(filter: ViewFilter): Row[] {
    return this.rows.filter((r) => matches(r, filter));
  }

  #apply(event: StreamEvent): void {
    this.state = reduce(this.state, event);
  }

  #clearTimer(): void {
    if (this.#timer) {
      clearTimeout(this.#timer);
      this.#timer = null;
    }
  }

  #reopen(): void {
    // A pending retry would otherwise fire on the new, live connection and report it as
    // `connecting`; and the old id must not receive a channel change meant for this one.
    this.#clearTimer();
    this.#streamId = null;
    this.#source?.close();
    this.#source = null;
    this.#open();
  }

  #open(): void {
    if (this.#stopped) return;
    // §5.1 is one connection. Belt to the layout's brace: `start()` is reachable from a
    // `$effect`, and an effect that runs while a retry is in flight would otherwise leave
    // the socket opened by the retry with nothing holding it -- orphaned, never closed,
    // and still delivering frames the client appends a second time.
    if (this.#source) return;
    const params = new URLSearchParams({ channels: this.#channels.join(',') });
    if (this.state.lastEventId) {
      params.set('last_event_id', this.state.lastEventId);
    } else if (this.#channels.includes('logs')) {
      // No resume point means the server sends the ring's backfill, which supersedes
      // whatever rows are held; keeping them would show the history twice.
      this.clearRows();
    }
    const source = new EventSource(`/api/v1/events?${params.toString()}`);
    this.#source = source;

    source.onopen = () => this.#apply({ kind: 'open' });

    source.addEventListener('hello', (e) => {
      const data = JSON.parse((e as MessageEvent).data) as { stream_id: string; generation: number };
      this.#streamId = data.stream_id;
      // A generation that went **backwards** is a different process answering, which is
      // exactly how §5.2 distinguishes an intended restart from a connection that merely
      // failed. Shown as one INFO line, never as a red banner.
      if (data.generation < this.generation) this.sawRestart = true;
      this.generation = data.generation;
    });

    source.addEventListener('component', (e) => {
      const ev = e as MessageEvent;
      this.#seen(ev.lastEventId);
      const frame = JSON.parse(ev.data) as ComponentFrame;
      if (frame.kind === 'snapshot') {
        this.components = frame.components;
      } else if (frame.kind === 'delta') {
        const i = this.components.findIndex((c) => c.id === frame.component.id);
        if (i >= 0) this.components[i] = frame.component;
        else this.components = [...this.components, frame.component];
      } else {
        this.components = this.components.filter((c) => c.id !== frame.id);
      }
      this.generation = frame.generation;
    });

    source.addEventListener('reading', (e) => {
      const ev = e as MessageEvent;
      this.#seen(ev.lastEventId);
      const frame = JSON.parse(ev.data) as ReadingFrame;
      this.readings = { ...this.readings, [frame.station_key]: frame };
    });

    source.addEventListener('log', (e) => {
      const ev = e as MessageEvent;
      this.#seen(ev.lastEventId);
      const entry = JSON.parse(ev.data) as Schemas['LogEntry'];
      this.rows = append(this.rows, [{ kind: 'entry', ts: entry.ts, entry }]);
    });

    source.addEventListener('traffic', (e) => {
      this.traffic = applyTraffic(this.traffic, JSON.parse((e as MessageEvent).data) as TrafficFrame);
    });

    source.addEventListener('gap', (e) => {
      const ev = e as MessageEvent;
      this.#seen(ev.lastEventId);
      const frame = JSON.parse(ev.data) as GapFrame;
      this.rows = append(this.rows, [
        { kind: 'gap', ts: frame.ts, stream: frame.stream, dropped: frame.dropped }
      ]);
    });

    source.addEventListener('caught_up', (e) => {
      const ev = e as MessageEvent;
      this.#seen(ev.lastEventId);
      this.#apply({ kind: 'caught_up' });
      if (this.#channels.includes('logs')) {
        this.rows = append(this.rows, [{ kind: 'caught_up', ts: new Date().toISOString() }]);
      }
    });

    source.addEventListener('heartbeat', (e) => this.#seen((e as MessageEvent).lastEventId));

    source.onerror = () => {
      source.close();
      if (this.#source === source) this.#streamId = null;
      // Only the current connection drives the backoff. A superseded one firing its own
      // error would otherwise increment `attempt` a second time and overwrite the single
      // `#timer`, so the schedule stops being §5.2's 1/2/4/8/15.
      if (this.#source !== source) return;
      this.#source = null;
      if (this.#stopped) return;
      const delayMs = delayFor(this.state.attempt);
      this.#apply({ kind: 'error', at: Date.now(), delayMs });
      // §5.2's `disconnected [Retry]`. Five attempts is the whole 1/2/4/8/15 ladder, so
      // this is "down for about half a minute" rather than "briefly restarting", which
      // is the distinction the state exists to draw. The timer below is still armed --
      // giving up on the *message* is not giving up on the connection.
      if (this.state.attempt >= 5) this.#apply({ kind: 'give_up' });
      this.#clearTimer();
      this.#timer = setTimeout(() => {
        this.#apply({ kind: 'retry_now' });
        this.#open();
      }, delayMs);
    };
  }

  #seen(id: string): void {
    if (id) this.#apply({ kind: 'event', id });
  }
}

/**
 * The application's one stream. A module-level singleton rather than a context, because
 * §5.1's "one connection" is a property of the whole page and a context would let a
 * second one exist by accident.
 */
export const stream = new Stream();
