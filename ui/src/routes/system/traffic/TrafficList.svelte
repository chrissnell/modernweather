<!--
  The request rows. Keyed by id, so a name or a finish arriving later patches its row in
  place rather than redrawing the list. Rows share one grid (subgrid), so a dragged
  column edge moves every row together.
-->
<script lang="ts">
  import { tick } from 'svelte';
  import { system as copy } from '$lib/copy';
  import { clock } from '$lib/format';
  import { client, tone, type TrafficEntry } from '$lib/sse/traffic';
  import {
    clampWidth,
    gridTemplate,
    MAX_WIDTH,
    MIN_WIDTH,
    type ColumnId, type ColumnPrefs } from './columns';

  interface Props {
    rows: TrafficEntry[];
    /** Keep the newest row in view as rows arrive. */
    follow: boolean;
    prefs: ColumnPrefs;
    onresize: (id: ColumnId, px: number) => void;
  }
  let { rows, follow, prefs, onresize }: Props = $props();

  let el: HTMLDivElement | undefined = $state();

  /** The width being dragged; saved once, when the drag ends. */
  let drag = $state<{ id: ColumnId; px: number } | null>(null);
  /** Each heading's drawn width, for the resize handles' spoken value. */
  let drawn = $state<Partial<Record<ColumnId, number>>>({});

  // Same array until a column is shown or hidden, so a width change leaves the rows alone.
  const shown = $derived(prefs.shown);
  const template = $derived(
    gridTemplate(drag ? { ...prefs, widths: { ...prefs.widths, [drag.id]: drag.px } } : prefs)
  );
  const showMethod = $derived(shown.includes('method'));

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

  function widthOf(id: ColumnId): number {
    if (drag?.id === id) return drag.px;
    return prefs.widths[id] ?? drawn[id] ?? 0;
  }

  function startResize(e: PointerEvent, id: ColumnId) {
    if (e.button !== 0) return;
    e.preventDefault();
    const handle = e.currentTarget as HTMLElement;
    const start = handle.parentElement!.getBoundingClientRect().width;
    const x0 = e.clientX;
    handle.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => (drag = { id, px: clampWidth(start + ev.clientX - x0) });
    const done = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('lostpointercapture', done);
      if (drag) onresize(drag.id, drag.px);
      drag = null;
    };
    handle.addEventListener('pointermove', move);
    // Fires after pointerup and pointercancel too, so a lost drag never lingers.
    handle.addEventListener('lostpointercapture', done);
  }

  /** Size a column to its longest entry, heading included, so nothing in it is cut. */
  function fit(id: ColumnId) {
    if (!el) return;
    const range = document.createRange();
    let widest = 0;
    // Measure the text unwrapped; a range's box is the text's own width, not the cell's.
    el.classList.add('measuring');
    for (const cell of el.querySelectorAll<HTMLElement>(`.col-${id}`)) {
      range.selectNodeContents(cell.querySelector('.label') ?? cell);
      widest = Math.max(widest, range.getBoundingClientRect().width);
    }
    el.classList.remove('measuring');
    if (widest > 0) onresize(id, clampWidth(Math.ceil(widest) + 1));
  }

  function nudge(e: KeyboardEvent, id: ColumnId) {
    const step = e.shiftKey ? 64 : 16;
    const w = (e.currentTarget as HTMLElement).parentElement!.getBoundingClientRect().width;
    if (e.key === 'ArrowLeft') onresize(id, clampWidth(w - step));
    else if (e.key === 'ArrowRight') onresize(id, clampWidth(w + step));
    else if (e.key === 'Enter') fit(id);
    else return;
    e.preventDefault();
  }

  /** Keep `drawn` up to date for one heading cell. */
  function measure(node: HTMLElement, id: ColumnId) {
    const ro = new ResizeObserver(([entry]) => {
      drawn[id] = Math.round(entry.borderBoxSize[0]?.inlineSize ?? node.offsetWidth);
    });
    ro.observe(node);
    return { destroy: () => ro.disconnect() };
  }
</script>

<!-- Focusable so keyboard users can scroll it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class="list"
  class:wrap={prefs.wrap}
  bind:this={el}
  role="log"
  aria-live="off"
  aria-label={copy.traffic.title}
  tabindex="0"
>
  <div class="grid" style:grid-template-columns={template}>
    <div class="row head">
      {#each shown as id (id)}
        <span class="cell col-{id}" class:num={id === 'took'} use:measure={id}>
          <span class="label">{copy.traffic.columns[id]}</span>
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
          <span
            class="grip"
            role="separator"
            aria-orientation="vertical"
            aria-valuenow={widthOf(id)}
            aria-valuemin={MIN_WIDTH}
            aria-valuemax={MAX_WIDTH}
            aria-valuetext={copy.traffic.pixels(widthOf(id))}
            aria-label={copy.traffic.resizeColumn(copy.traffic.columns[id])}
            title={copy.traffic.resizeColumn(copy.traffic.columns[id])}
            tabindex="0"
            onpointerdown={(e) => startResize(e, id)}
            ondblclick={() => fit(id)}
            onkeydown={(e) => nudge(e, id)}
          ></span>
        </span>
      {/each}
    </div>
    {#each rows as r (r.id)}
      {@const c = who(r)}
      <div class="row">
        {#each shown as id (id)}
          {#if id === 'ts'}
            <span class="cell col-ts dim">{clock(r.ts)}</span>
          {:else if id === 'from'}
            <span class="cell col-from cut" title={detail(r)}>{r.host ?? r.ip}</span>
          {:else if id === 'ip'}
            <span class="cell col-ip cut">{r.ip}</span>
          {:else if id === 'host'}
            <span class="cell col-host cut">{r.host ?? ''}</span>
          {:else if id === 'kind'}
            <span class="cell col-kind dim">{copy.traffic.kinds[r.kind]}</span>
          {:else if id === 'client'}
            <span class="cell col-client cut c-{c.kind}" title={r.user_agent ?? undefined}
              >{c.name}{#if c.build}{' '}<span class="build">{c.build}</span>{/if}</span
            >
          {:else if id === 'agent'}
            <span class="cell col-agent cut dim" title={r.user_agent ?? undefined}
              >{r.user_agent ?? ''}</span
            >
          {:else if id === 'site'}
            <span class="cell col-site cut">{r.site ?? ''}</span>
          {:else if id === 'via'}
            <span class="cell col-via cut dim">{r.via ?? ''}</span>
          {:else if id === 'method'}
            <span class="cell col-method dim">{r.kind === 'grpc' ? '' : r.method}</span>
          {:else if id === 'path'}
            <span class="cell col-path cut" title={r.path}>
              {#if r.kind !== 'grpc' && !showMethod}<span class="method">{r.method}</span>{/if}{r.path}
            </span>
          {:else if id === 'status'}
            <span class="cell col-status dim">{r.status}</span>
          {:else if id === 'result'}
            <span class="cell col-result cut result t-{tone(r)}">{result(r)}</span>
          {:else if id === 'took'}
            <span class="cell col-took num dim">{took(r)}</span>
          {/if}
        {/each}
      </div>
    {/each}
  </div>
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
  .grid {
    display: grid;
    /* As wide as the view, wider only when the columns need it; then it scrolls sideways. */
    width: fit-content;
    min-width: 100%;
    column-gap: var(--space-3);
  }
  .row {
    display: grid;
    grid-template-columns: subgrid;
    grid-column: 1 / -1;
    padding-block: 2px;
  }
  /* Track 1 is the empty left edge. */
  @media not all and (max-width: 720px) {
    .row > :first-child {
      grid-column-start: 2;
    }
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
  .cell {
    min-width: 0;
  }
  .head .cell {
    position: relative;
    white-space: nowrap;
  }
  .head .label {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* The drag handle straddles the gap after each heading. */
  .grip {
    position: absolute;
    top: -6px;
    bottom: -6px;
    right: calc(var(--space-3) / -2 - 4px);
    width: 9px;
    cursor: col-resize;
    touch-action: none;
    z-index: 2;
  }
  .grip::after {
    content: '';
    position: absolute;
    top: 25%;
    bottom: 25%;
    left: 4px;
    width: 1px;
    background: var(--rule);
  }
  .grip:hover::after,
  .grip:focus-visible::after {
    top: 0;
    bottom: 0;
    background: var(--accent);
  }
  .grip:focus-visible {
    outline: none;
    box-shadow: var(--focus);
  }
  .dim {
    color: var(--ink-3);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cut {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .wrap .cut,
  .wrap .dim {
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .list:global(.measuring) .cell {
    white-space: nowrap;
  }
  .col-client {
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
  /* Narrow screens: a two-line card per request, whatever columns are chosen. */
  @media (max-width: 720px) {
    .grid {
      display: block;
      width: auto;
    }
    .row {
      grid-template-columns: auto minmax(0, 1fr) auto;
      column-gap: var(--space-3);
      padding: 2px var(--space-3);
    }
    .head,
    .row > .cell {
      display: none;
    }
    .row > .col-ts,
    .row > .col-from,
    .row > .col-result,
    .row > .col-client,
    .row > .col-path {
      display: block;
    }
    .col-ts {
      grid-column: 1;
      grid-row: 1;
    }
    .col-from {
      grid-column: 2;
      grid-row: 1;
    }
    .col-result {
      grid-column: 3;
      grid-row: 1;
    }
    .col-path,
    .col-client {
      grid-column: 1 / -1;
    }
  }
</style>
