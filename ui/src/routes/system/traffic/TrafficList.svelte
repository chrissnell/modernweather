<!--
  The request rows. Keyed by id, so a name or a finish arriving later patches its row in
  place rather than redrawing the list.
-->
<script lang="ts">
  import { tick } from 'svelte';
  import { system as copy } from '$lib/copy';
  import { clock } from '$lib/format';
  import { client, tone, type TrafficEntry } from '$lib/sse/traffic';

  interface Props {
    rows: TrafficEntry[];
    /** Keep the newest row in view as rows arrive. */
    follow: boolean;
  }
  let { rows, follow }: Props = $props();

  let el: HTMLDivElement | undefined = $state();

  $effect(() => {
    void rows.length;
    void rows.at(-1);
    if (!follow || !el) return;
    const box = el;
    void tick().then(() => (box.scrollTop = box.scrollHeight));
  });

  function result(r: TrafficEntry): string {
    if (r.kind === 'grpc' && r.grpc_status != null) {
      if (r.grpc_status === 0) return copy.traffic.ok;
      return copy.traffic.grpcResults[r.grpc_status] ?? copy.traffic.grpcError(r.grpc_status);
    }
    return String(r.status);
  }

  function took(r: TrafficEntry): string {
    if (r.duration_ms == null) return copy.traffic.open;
    if (r.duration_ms < 1_000) return copy.traffic.took.ms(r.duration_ms);
    const s = r.duration_ms / 1_000;
    return s < 60 ? copy.traffic.took.s(s) : copy.traffic.took.min(Math.round(s / 60));
  }

  /** The client in words; an app's build goes after its version, where a cut loses it first. */
  function who(r: TrafficEntry): { kind: string; name: string; build?: string } {
    const c = client(r.user_agent);
    if (!c) return { kind: 'other', name: copy.traffic.noClient };
    if (c.kind === 'app' && c.version && c.build) {
      return { kind: 'app', name: `${c.name} ${c.version}`, build: copy.traffic.build(c.build) };
    }
    return c;
  }

  function detail(r: TrafficEntry): string {
    return [r.host ? `${r.host} (${r.ip})` : r.ip, r.via ? copy.traffic.via(r.via) : null, r.site]
      .filter(Boolean)
      .join('\n');
  }
</script>

<!-- Focusable so keyboard users can scroll it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class="list"
  bind:this={el}
  role="log"
  aria-live="off"
  aria-label={copy.traffic.title}
  tabindex="0"
>
  <div class="row head" aria-hidden="true">
    <span>{copy.traffic.columns.ts}</span>
    <span>{copy.traffic.columns.from}</span>
    <span>{copy.traffic.columns.kind}</span>
    <span>{copy.traffic.columns.client}</span>
    <span>{copy.traffic.columns.path}</span>
    <span>{copy.traffic.columns.result}</span>
    <span class="num">{copy.traffic.columns.took}</span>
  </div>
  {#each rows as r (r.id)}
    {@const c = who(r)}
    <div class="row">
      <span class="ts">{clock(r.ts)}</span>
      <span class="from" title={detail(r)}>{r.host ?? r.ip}</span>
      <span class="kind">{copy.traffic.kinds[r.kind]}</span>
      <span class="client c-{c.kind}" title={r.user_agent ?? undefined}
        >{c.name}{#if c.build}{" "}<span class="build">{c.build}</span>{/if}</span
      >
      <span class="path" title={r.path}>
        {#if r.kind !== 'grpc'}<span class="method">{r.method}</span>{/if}{r.path}
      </span>
      <span class="result t-{tone(r)}">{result(r)}</span>
      <span class="num took">{took(r)}</span>
    </div>
  {/each}
</div>

<style>
  .list {
    height: min(65vh, 36rem);
    overflow: auto;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--bg-sunk);
    font-family: var(--font-mono);
    font-size: 12.5px;
    line-height: 1.55;
  }
  .row {
    display: grid;
    grid-template-columns: 6.5rem minmax(7rem, 1fr) 6rem minmax(8rem, 1.6fr) minmax(0, 2fr) 6rem 4.5rem;
    gap: 0 var(--space-3);
    padding: 2px var(--space-3);
  }
  .row:hover {
    background: var(--bg-hover);
  }
  .head {
    position: sticky;
    top: 0;
    z-index: 1;
    padding-block: 6px;
    background: var(--bg-sunk);
    border-bottom: 1px solid var(--rule);
    font-family: var(--font);
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--ink-2);
  }
  .head:hover {
    background: var(--bg-sunk);
  }
  .ts,
  .kind,
  .took {
    color: var(--ink-3);
    white-space: nowrap;
  }
  .from,
  .client,
  .path {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .client {
    color: var(--ink-2);
  }
  .c-app {
    color: var(--ink);
  }
  .build {
    color: var(--ink-3);
  }
  .c-bot,
  .c-other {
    color: var(--ink-3);
  }
  .method {
    margin-right: 0.5em;
    color: var(--ink-3);
  }
  .num {
    text-align: right;
  }
  .result {
    font-weight: 700;
  }
  .t-success {
    color: var(--ok);
  }
  .t-warning {
    color: var(--warn-ink);
  }
  .t-danger {
    color: var(--bad);
  }
  .t-neutral {
    color: var(--ink-3);
  }
  @media (max-width: 720px) {
    .row {
      grid-template-columns: auto minmax(0, 1fr) auto;
    }
    .head,
    .kind,
    .took {
      display: none;
    }
    .result {
      grid-column: 3;
      grid-row: 1;
    }
    .path,
    .client {
      grid-column: 1 / -1;
    }
  }
</style>
