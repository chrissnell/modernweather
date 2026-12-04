<!--
  Station diagnostics. The on-demand checks need `POST /api/v1/checks/*`, which does not
  exist yet, so they show as not available rather than as buttons that do nothing; the
  page stays because problem summaries link here.
-->
<script lang="ts">
  import { page } from '$app/state';
  import { stations as copy } from '$lib/copy';
  import { stream } from '$lib/sse/stream.svelte';
  import { Section } from '$lib/ui';

  const key = $derived(page.params.key ?? '');
  const component = $derived(
    stream.components.find((c) => c.display.section === 'stations' && c.id.endsWith(`:${key}`))
  );
</script>

<Section title={copy.diagnostics.current}>
  {#if component}
    <p>{component.sentence}</p>
    {#if component.last_error}
      <pre>{component.last_error}</pre>
    {/if}
    {#each component.notes as note (note)}
      <p class="muted">{note}</p>
    {/each}
  {:else}
    <p class="muted">{copy.diagnostics.nothingRunning}</p>
  {/if}
  <p class="log">
    <a href={`/system/activity?station=${key}`}>{copy.diagnostics.perStationLog}</a>
  </p>
</Section>

<style>
  pre {
    margin: var(--space-2) 0;
    padding: var(--space-3);
    overflow-x: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    background: var(--bg-sunk);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }
  p + p {
    margin-top: var(--space-1);
  }
  .log {
    margin-top: var(--space-4);
  }
</style>
