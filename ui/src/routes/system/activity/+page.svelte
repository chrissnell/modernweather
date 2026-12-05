<!--
  Activity: the merged log, and the one page that subscribes to the `logs` channel.
  The view filters only change what is shown; "Show more detail" changes what is recorded,
  and a standing debug/trace override stays visible with a Stop, because left on it
  quietly fills the ring. Gaps are marked inline; the buffer is capped at BUFFER_CAP.
-->
<script lang="ts">
  import { page } from '$app/state';
  import { api, asFailure, unwrap } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { common, system as copy } from '$lib/copy';
  import { BUFFER_CAP, gapBurst, type Row, type ViewFilter } from '$lib/sse/buffer';
  import { config } from '$lib/live/config.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { isStale } from '$lib/sse/machine';
  import { Notice, PageHeader, Section, toast } from '$lib/ui';
  import LogList from './LogList.svelte';

  let level = $state<ViewFilter['level']>('info');
  let streamFilter = $state<ViewFilter['stream']>('both');
  let station = $state<string | null>(page.url.searchParams.get('station'));
  let search = $state('');
  let paused = $state(false);
  let follow = $state(true);

  let frozen = $state<Row[]>([]);
  let levels = $state<Schemas['LogLevelsView'] | null>(null);
  let overrideTarget = $state('');
  let overrideLevel = $state('debug');
  let overrideFor = $state('10m');

  $effect(() => {
    void config.load();
    void refreshLevels();
  });

  async function refreshLevels() {
    try {
      levels = unwrap(await api.GET('/api/v1/runtime/log-levels'));
    } catch (e) {
      void asFailure(e);
    }
  }

  const filter = $derived<ViewFilter>({ level, stream: streamFilter, station, search });

  // Pause freezes the list rather than the connection: the records keep arriving and keep
  // being buffered, so resuming shows what happened while the operator was reading.
  const rows = $derived(paused ? frozen : stream.visible(filter));

  function togglePause(next: boolean) {
    if (next) frozen = stream.visible(filter);
    paused = next;
  }

  const burst = $derived(gapBurst(stream.rows, stream.now));
  const stale = $derived(isStale(stream.state));

  const stationOptions = $derived([
    { value: '', label: 'Every station' },
    ...config.stations.map((s) => ({ value: s.key, label: s.name }))
  ]);

  /**
   * §5.5: the target picker lists plain names and maps to a `tracing` target here.
   * A station is `station:<key>`: drivers log `station` as an event field, which a
   * directive cannot select on, so `raise()` records all of `mw_station` and narrows
   * the view to that station instead.
   */
  const STATION_PREFIX = 'station:';
  const targetOptions = $derived([
    { value: '', label: 'Everything' },
    ...config.stations.map((s) => ({
      value: `${STATION_PREFIX}${s.key}`,
      label: `${s.name} (${s.kind_display})`
    })),
    { value: 'mw_output', label: 'Uploads to weather services' },
    { value: 'mw_store', label: 'The weather database' },
    { value: 'mw_api_mgmt', label: 'This admin interface' }
  ]);

  const TTLS: Record<string, string> = {
    '5m': copy.activity.moreDetail.durations['5m'],
    '10m': copy.activity.moreDetail.durations['10m'],
    '30m': copy.activity.moreDetail.durations['30m'],
    '1h': copy.activity.moreDetail.durations['1h'],
    forever: copy.activity.moreDetail.durations.forever
  };

  /**
   * The directive the server installs. `GET /api/v1/runtime/log-levels` reports one
   * directive and `POST /api/v1/runtime/log-level` installs one, so a TTL is expressed by
   * the UI scheduling the revert rather than by the server holding a timer -- which is
   * stated rather than implied, because W3 §5.5 puts the expiry in the supervisor's heap
   * and that half is not on this surface yet. A TTL-less override is therefore the honest
   * default here and the chip below is what keeps it visible.
   */
  async function raise() {
    const stationKey = overrideTarget.startsWith(STATION_PREFIX)
      ? overrideTarget.slice(STATION_PREFIX.length)
      : null;
    const target = stationKey !== null ? 'mw_station' : overrideTarget;
    const directive = target ? `info,${target}=${overrideLevel}` : overrideLevel;
    try {
      unwrap(await api.POST('/api/v1/runtime/log-level', { body: { directive } }));
      await refreshLevels();
      // Recording more is no use if the view still hides it.
      if (level !== 'trace') level = overrideLevel as ViewFilter['level'];
      if (stationKey !== null) station = stationKey;
      toast('Recording extra detail.', 'success');
      if (overrideFor !== 'forever') {
        const ms =
          { '5m': 300_000, '10m': 600_000, '30m': 1_800_000, '1h': 3_600_000 }[overrideFor] ??
          600_000;
        setTimeout(() => void reset(), ms);
      }
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    }
  }

  async function reset() {
    try {
      unwrap(await api.POST('/api/v1/runtime/log-level', { body: { directive: null } }));
      await refreshLevels();
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    }
  }

  /** Whether the capture level is above the level the process started with. */
  // A bare level too, not just `target=level`: `raise()` sends `debug` with no `=` when
  // no target is chosen, and that is the case the chip exists for -- "debug left on
  // forever quietly fills the ring".
  const standing = $derived(
    Boolean(levels && /(^|[,=])\s*(debug|trace)\b/.test(levels.directive))
  );

  function download() {
    const text = stream.rows
      .filter((r) => r.kind === 'entry')
      .map((r) =>
        r.kind === 'entry'
          ? `${r.entry.ts} ${r.entry.level} ${r.entry.target} ${r.entry.message}`
          : ''
      )
      .join('\n');
    const url = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
    const a = document.createElement('a');
    a.href = url;
    a.download = 'activity.log';
    a.click();
    URL.revokeObjectURL(url);
  }
</script>

<svelte:head><title>{copy.activity.title} · ModernWeather</title></svelte:head>

<PageHeader title={copy.activity.title}>
  {#snippet actions()}
    <button class="btn" type="button" onclick={download}>{copy.activity.download}</button>
  {/snippet}
</PageHeader>

{#if standing}
  <div class="notice">
    <Notice tone="warning" title={copy.activity.moreDetail.standing(levels?.directive ?? '')}>
      {#snippet actions()}
        <button class="btn btn-sm" type="button" onclick={reset}>{copy.activity.moreDetail.stop}</button>
      {/snippet}
    </Notice>
  </div>
{/if}

<div class="toolbar">
  <label>
    <span class="visually-hidden">{copy.activity.filters.level}</span>
    <select bind:value={level}>
      <option value="error">{copy.activity.levels.error}</option>
      <option value="warn">{copy.activity.levels.warn}</option>
      <option value="info">{copy.activity.levels.info}</option>
      <option value="debug">{copy.activity.levels.debug}</option>
      <option value="trace">{copy.activity.levels.trace}</option>
    </select>
  </label>
  <label>
    <span class="visually-hidden">{copy.activity.filters.stream}</span>
    <select bind:value={streamFilter}>
      <option value="both">{copy.activity.streams.both}</option>
      <option value="app">{copy.activity.streams.app}</option>
      <option value="access">{copy.activity.streams.access}</option>
    </select>
  </label>
  {#if config.stations.length > 0 || station}
    <label>
      <span class="visually-hidden">{copy.activity.filters.station}</span>
      <select value={station ?? ''} onchange={(e) => (station = e.currentTarget.value || null)}>
        {#each stationOptions as o (o.value)}
          <option value={o.value}>{o.label}</option>
        {/each}
      </select>
    </label>
  {/if}
  <label class="search">
    <span class="visually-hidden">{copy.activity.filters.search}</span>
    <input type="search" placeholder={copy.activity.filters.search} bind:value={search} />
  </label>
  <div class="toggles">
    <button
      class="btn btn-sm"
      type="button"
      aria-pressed={paused}
      onclick={() => togglePause(!paused)}
    >
      {paused ? copy.activity.resume : copy.activity.pause}
    </button>
    <label class="check">
      <input type="checkbox" bind:checked={follow} />
      {copy.activity.autoscroll}
    </label>
  </div>
</div>

{#if burst}
  <p class="warn">{copy.activity.gapRepeated}</p>
{/if}
{#if stale}
  <p class="warn">{common.offline} {common.offlineHint}</p>
{/if}

{#if rows.length === 0}
  <p class="empty muted">{copy.activity.empty.body}</p>
{:else}
  <LogList {rows} {follow} />
{/if}

{#if stream.rows.length >= BUFFER_CAP}
  <p class="dim cap">
    {copy.activity.bufferCap(BUFFER_CAP)}
    <a href="/api/v1/logs?limit=2000" target="_blank" rel="noreferrer">{copy.activity.fullLog}</a>
  </p>
{/if}

<div class="more">
  <Section title={copy.activity.moreDetail.heading}>
    <p class="dim note">{copy.activity.moreDetail.captureNote}</p>
    <div class="detail">
      <label>
        <span>{copy.activity.moreDetail.forLabel}</span>
        <select class="w-md" bind:value={overrideTarget}>
          {#each targetOptions as o (o.value)}
            <option value={o.value}>{o.label}</option>
          {/each}
        </select>
      </label>
      <label>
        <span>{copy.activity.moreDetail.detailLabel}</span>
        <select class="w-sm" bind:value={overrideLevel}>
          <option value="debug">Detailed (debug)</option>
          <option value="trace">Everything (trace)</option>
        </select>
      </label>
      <label>
        <span>{copy.activity.moreDetail.durationLabel}</span>
        <select class="w-sm" bind:value={overrideFor}>
          {#each Object.entries(TTLS) as [value, label] (value)}
            <option {value}>{label}</option>
          {/each}
        </select>
      </label>
      <button class="btn btn-primary" type="button" onclick={raise}>
        {copy.activity.moreDetail.turnOn}
      </button>
    </div>
  </Section>
</div>

<style>
  .notice {
    margin-bottom: var(--space-4);
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .toolbar select {
    width: auto;
  }
  .search {
    flex: 1 1 12rem;
    max-width: 22rem;
  }
  .toggles {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-left: auto;
  }
  .check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: var(--text-sm);
    font-weight: 600;
    cursor: pointer;
  }
  .warn {
    margin-bottom: var(--space-2);
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--warn-ink);
  }
  .empty {
    padding: var(--space-6) 0;
  }
  .cap {
    margin-top: var(--space-2);
  }
  .more {
    margin-top: var(--space-7);
  }
  .note {
    margin-bottom: var(--space-4);
  }
  .detail {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--space-4);
  }
  .detail label {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-weight: 600;
    min-width: 0;
  }
  @media (max-width: 720px) {
    .toolbar select,
    .search {
      flex: 1 1 100%;
      max-width: none;
      width: 100%;
    }
    .toolbar label:not(.check) {
      flex: 1 1 100%;
    }
    .toggles {
      margin-left: 0;
    }
    .detail label {
      flex: 1 1 100%;
    }
  }
</style>
