<!--
  Traffic: requests to the public listener (website, REST and gRPC data), live. The one
  page that subscribes to the `traffic` channel. Filters only change what is shown; the
  server keeps the newest 500 whether or not anyone is watching.
-->
<script lang="ts">
  import { common, system as copy } from '$lib/copy';
  import { stream } from '$lib/sse/stream.svelte';
  import { isStale } from '$lib/sse/machine';
  import {
    matchesTraffic,
    type ClientKind,
    TRAFFIC_CAP,
    type TrafficEntry,
    type TrafficKind
  } from '$lib/sse/traffic';
  import { PageHeader } from '$lib/ui';
  import TrafficList from './TrafficList.svelte';
  import ColumnsMenu from './ColumnsMenu.svelte';
  import { defaultPrefs, parsePrefs, STORAGE_KEY, type ColumnId, type ColumnPrefs } from './columns';

  const KINDS: TrafficKind[] = ['web', 'rest', 'grpc'];
  const CLIENTS: ClientKind[] = ['browser', 'app', 'bot', 'other'];

  let shown = $state<Record<TrafficKind, boolean>>({ web: true, rest: true, grpc: true });
  let clients = $state<Record<ClientKind, boolean>>({
    browser: true,
    app: true,
    bot: true,
    other: true
  });
  let search = $state('');
  let paused = $state(false);
  let follow = $state(true);
  let frozen = $state<TrafficEntry[]>([]);
  let prefs = $state<ColumnPrefs>(parsePrefs(stored()));

  // Storage can be blocked (private windows); the columns then last only for this visit.
  function stored(): string | null {
    try {
      return localStorage.getItem(STORAGE_KEY);
    } catch {
      return null;
    }
  }
  function store(value: string | null) {
    try {
      if (value == null) localStorage.removeItem(STORAGE_KEY);
      else localStorage.setItem(STORAGE_KEY, value);
    } catch {
      /* kept in memory only */
    }
  }
  function setPrefs(next: ColumnPrefs) {
    prefs = next;
    store(JSON.stringify(next));
  }
  function resize(id: ColumnId, px: number) {
    setPrefs({ ...prefs, widths: { ...prefs.widths, [id]: px } });
  }
  function resetColumns() {
    prefs = defaultPrefs();
    store(null);
  }

  const filter = $derived({
    kinds: new Set(KINDS.filter((k) => shown[k])),
    clients: new Set(CLIENTS.filter((c) => clients[c])),
    search
  });
  // Pause freezes the list, not the connection: rows keep arriving and resuming shows them.
  const source = $derived(paused ? frozen : stream.traffic);
  const rows = $derived(source.filter((r) => matchesTraffic(r, filter)));
  const stale = $derived(isStale(stream.state));

  function togglePause(next: boolean) {
    if (next) frozen = stream.traffic;
    paused = next;
  }
</script>

<svelte:head><title>{copy.traffic.title} · ModernWeather</title></svelte:head>

<PageHeader title={copy.traffic.title} />

<p class="dim blurb">{copy.traffic.blurb}</p>

<div class="toolbar">
  <div class="kinds" role="group" aria-label={copy.traffic.columns.kind}>
    {#each KINDS as k (k)}
      <button
        class="btn btn-sm chip"
        type="button"
        aria-pressed={shown[k]}
        onclick={() => (shown[k] = !shown[k])}
      >
        {copy.traffic.kinds[k]}
      </button>
    {/each}
  </div>
  <div class="kinds" role="group" aria-label={copy.traffic.columns.client}>
    {#each CLIENTS as c (c)}
      <button
        class="btn btn-sm chip"
        type="button"
        aria-pressed={clients[c]}
        onclick={() => (clients[c] = !clients[c])}
      >
        {copy.traffic.clients[c]}
      </button>
    {/each}
  </div>
  <label class="search">
    <span class="visually-hidden">{copy.traffic.search}</span>
    <input type="search" placeholder={copy.traffic.search} bind:value={search} />
  </label>
  <div class="toggles">
    <button class="btn btn-sm" type="button" aria-pressed={paused} onclick={() => togglePause(!paused)}>
      {paused ? copy.traffic.resume : copy.traffic.pause}
    </button>
    <label class="check">
      <input type="checkbox" bind:checked={follow} />
      {copy.traffic.autoscroll}
    </label>
    <ColumnsMenu {prefs} onchange={setPrefs} onreset={resetColumns} />
  </div>
</div>

{#if stale}
  <p class="warn">{common.offline} {common.offlineHint}</p>
{/if}

{#if rows.length === 0}
  <p class="empty muted">
    {source.length === 0 ? copy.traffic.empty : copy.traffic.emptyFiltered}
  </p>
{:else}
  <TrafficList {rows} {follow} {prefs} onresize={resize} />
{/if}

{#if stream.traffic.length >= TRAFFIC_CAP}
  <p class="dim cap">{copy.traffic.cap(TRAFFIC_CAP)}</p>
{/if}

<style>
  .blurb {
    margin-bottom: var(--space-4);
    max-width: 60ch;
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .kinds {
    display: inline-flex;
    gap: var(--space-1, 4px);
  }
  .chip[aria-pressed='false'] {
    opacity: 0.55;
    text-decoration: line-through;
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
  @media (max-width: 720px) {
    .search {
      flex-basis: 100%;
      max-width: none;
    }
    .toggles {
      margin-left: 0;
    }
  }
</style>
