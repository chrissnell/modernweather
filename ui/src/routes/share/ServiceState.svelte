<!--
  What a sharing service is doing now: what it is waiting on (cause beside effect, with a
  link to the cause), its schedule, and the last error. Settings stay editable below.
-->
<script lang="ts">
  import type { Schemas } from '$lib/api/client';
  import { share as copy } from '$lib/copy';
  import { Notice } from '$lib/ui';
  import ScheduleLine from '$lib/components/ScheduleLine.svelte';
  import { stream } from '$lib/sse/stream.svelte';

  interface Props {
    /** Every running part of this service; the first one speaks for its schedule. */
    parts: Schemas['ComponentView'][];
    /** Shown under the last error, when there is one. */
    errorNote?: string;
  }

  let { parts, errorNote }: Props = $props();

  const primary = $derived(parts[0]);

  const blockers = $derived.by(() => {
    const seen = new Map<string, Schemas['Blocker']>();
    for (const c of parts) {
      for (const b of c.waiting_on) {
        if (!seen.has(b.provider_display)) seen.set(b.provider_display, b);
      }
    }
    return [...seen.values()];
  });

  const notes = $derived([...new Set(parts.flatMap((c) => c.notes))]);
</script>

{#each blockers as b (b.provider_display)}
  <div class="notice">
    <Notice tone="info" title={copy.waiting.title(b.provider_display)} role="status">
      {copy.waiting.body}
      {#snippet actions()}
        {#if b.href}<a class="btn btn-sm" href={b.href}>{copy.waiting.open}</a>{/if}
      {/snippet}
    </Notice>
  </div>
{/each}

{#if primary}
<div class="state">
    <ScheduleLine schedule={primary.schedule} now={stream.now} />
    {#each notes as note (note)}
      <p class="muted">{note}</p>
    {/each}
    {#if primary.last_error}
      <p class="label">{copy.upload.lastError}</p>
      <pre>{primary.last_error}</pre>
      {#if errorNote}<p class="muted">{errorNote}</p>{/if}
    {/if}
</div>
{/if}

<style>
  .notice {
    max-width: var(--form-max);
    margin-bottom: var(--space-5);
  }
  .state {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-bottom: var(--space-7);
    max-width: 68ch;
  }
  .label {
    margin-top: var(--space-2);
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--ink-2);
  }
  pre {
    margin: 0;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    color: var(--bad);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
