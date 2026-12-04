<!--
  The log lines. Gap and live-boundary markers render inline, in place, never as toasts.
  Rows are keyed by object: the buffer drops from the front as it appends, and an
  index key would rewrite every line on every entry once the cap is reached.
-->
<script lang="ts">
  import { tick } from 'svelte';
  import { system as copy } from '$lib/copy';
  import { clock } from '$lib/format';
  import type { Row } from '$lib/sse/buffer';

  interface Props {
    rows: Row[];
    /** Keep the newest line in view as rows arrive. */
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

  function levelClass(level: string): string {
    const l = level.toLowerCase();
    return l === 'error' || l === 'warn' || l === 'debug' || l === 'trace' ? l : 'info';
  }
</script>

<!-- Focusable so keyboard users can scroll it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class="log"
  bind:this={el}
  role="log"
  aria-live="off"
  aria-label={copy.activity.title}
  tabindex="0"
>
  <div class="line head" aria-hidden="true">
    <span>{copy.activity.columns.ts}</span>
    <span>{copy.activity.columns.level}</span>
    <span>{copy.activity.columns.target}</span>
    <span>{copy.activity.columns.message}</span>
  </div>
  {#each rows as row (row)}
    {#if row.kind === 'entry'}
      {@const e = row.entry}
      <div class="line lv-{levelClass(e.level)}">
        <span class="ts">{clock(row.ts)}</span>
        <span class="lv">{e.level.toUpperCase()}</span>
        <span class="where" title={e.target}>{e.spans.at(-1) ?? e.target}</span>
        <span class="msg">
          {e.message}
          {#if e.causes.length > 0}<span class="cause">{e.causes.join(' → ')}</span>{/if}
        </span>
      </div>
    {:else if row.kind === 'gap'}
      <div class="marker gap"><span>{clock(row.ts)} · {row.stream} · {copy.activity.gap(row.dropped)}</span></div>
    {:else}
      <div class="marker boundary"><span>— {copy.activity.caughtUp} —</span></div>
    {/if}
  {/each}
</div>

<style>
  .log {
    height: min(60vh, 32rem);
    overflow: auto;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--bg-sunk);
    font-family: var(--font-mono);
    font-size: 12.5px;
    line-height: 1.55;
  }
  .line {
    display: grid;
    grid-template-columns: 6.5rem 3.5rem minmax(5rem, 11rem) minmax(0, 1fr);
    gap: 0 var(--space-3);
    padding: 2px var(--space-3);
  }
  .line:hover {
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
  .where {
    color: var(--ink-3);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .lv {
    font-weight: 700;
    color: var(--ink-3);
  }
  .lv-error .lv {
    color: var(--bad);
  }
  .lv-warn .lv {
    color: var(--warn-ink);
  }
  .lv-error .msg {
    color: var(--bad);
  }
  .lv-debug .msg,
  .lv-trace .msg {
    color: var(--ink-2);
  }
  .msg {
    min-width: 0;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .cause {
    display: block;
    color: var(--ink-2);
  }
  .marker {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: 4px var(--space-3);
    font-family: var(--font);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .marker::before,
  .marker::after {
    content: '';
    flex: 1;
    border-top: 1px solid var(--rule);
  }
  .gap {
    color: var(--warn-ink);
  }
  .gap::before,
  .gap::after {
    border-top-style: dashed;
    border-color: color-mix(in srgb, var(--warn) 50%, transparent);
  }
  .boundary {
    color: var(--ok);
  }
  @media (max-width: 720px) {
    .line {
      grid-template-columns: auto auto minmax(0, 1fr);
    }
    .head {
      display: none;
    }
    .msg {
      grid-column: 1 / -1;
    }
  }
</style>
