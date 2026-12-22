<script lang="ts" module>
  import type { Health } from '../lib/rules';

  export interface Cell {
    label: string;
    value: string;
    /** A status word after the value, coloured by health. */
    status?: { word: string; health: Health };
    /** Shown on hover and to screen readers. */
    hint?: string;
  }
</script>

<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    title: string;
    id?: string;
    cells: Cell[];
    columns?: number;
    extra?: Snippet;
  }

  let { title, id, cells, columns = 3, extra }: Props = $props();
</script>

<section class={['cells', { wide: columns > 3 }]} {id} aria-labelledby={id ? `${id}-title` : undefined}>
  <h2 class="group-title" id={id ? `${id}-title` : undefined}>{title}</h2>
  <dl style:--columns={columns}>
    {#each cells as c (c.label)}
      <div class="cell" title={c.hint}>
        <dt>{c.label}</dt>
        <dd>
          <span class="value">{c.value}</span>
          {#if c.status}<span class="status" data-health={c.status.health}>{c.status.word}</span>{/if}
        </dd>
      </div>
    {/each}
  </dl>
  {@render extra?.()}
</section>

<style>
  .wide {
    container-type: inline-size;
  }
  dl {
    display: grid;
    grid-template-columns: repeat(var(--columns), minmax(0, 1fr));
    column-gap: 14px;
  }
  .cell {
    border-bottom: 1px solid var(--hairline);
    padding: 7px 0 6px;
    min-width: 0;
  }
  dt {
    font-size: 12px;
    color: var(--secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  dd {
    display: flex;
    align-items: baseline;
    gap: 6px;
    flex-wrap: wrap;
  }
  .value {
    font-size: 18px;
    font-weight: 500;
    white-space: nowrap;
  }
  .status {
    font-size: 12px;
    font-weight: 600;
  }
  [data-health='good'] {
    color: var(--good);
  }
  [data-health='fair'] {
    color: var(--fair);
  }
  [data-health='bad'] {
    color: var(--bad);
  }
  @container (max-width: 940px) {
    .wide dl {
      grid-template-columns: repeat(3, minmax(0, 1fr));
    }
  }
  @media (max-width: 520px) {
    dl {
      grid-template-columns: repeat(min(var(--columns), 2), minmax(0, 1fr));
    }
  }
</style>
