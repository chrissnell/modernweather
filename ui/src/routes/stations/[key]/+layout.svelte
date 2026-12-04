<!--
  A station's header and its three sub-pages. They are real routes, not tab panes, so the
  status page can be linked to directly.
-->
<script lang="ts">
  import { page } from '$app/state';
  import { config } from '$lib/live/config.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { stations as copy } from '$lib/copy';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { Notice, PageHeader, Status, SubNav } from '$lib/ui';
  import type { Snippet } from 'svelte';

  let { children }: { children: Snippet } = $props();

  const key = $derived(page.params.key ?? '');
  const station = $derived(config.station(key));
  const component = $derived(
    stream.components.find((c) => c.display.section === 'stations' && c.id.endsWith(`:${key}`))
  );

  $effect(() => {
    if (!config.value) void config.load();
  });

  const base = $derived(`/stations/${key}`);
  const items = $derived([
    { href: base, label: copy.settings.title },
    { href: `${base}/status`, label: copy.status.title },
    { href: `${base}/diagnostics`, label: copy.diagnostics.title }
  ]);
</script>

<svelte:head><title>{station?.name ?? key} · RemoteWeather</title></svelte:head>

<PageHeader
  title={station?.name ?? key}
  description={station?.kind_display ?? null}
  back={{ href: '/stations', label: copy.list.title }}
>
  {#snippet status()}
    {#if component}
      <StatusBadge
        badge={component.badge}
        state={component.state}
        live={Boolean(stream.readings[key])}
      />
    {:else if station && !station.collecting}
      <Status tone="neutral" label={copy.status.notCollecting} />
    {/if}
  {/snippet}
</PageHeader>

{#if component && (component.badge.tone === 'danger' || component.badge.tone === 'warning')}
  <div class="trouble">
    <Notice tone={component.badge.tone} title={component.sentence}>
      {#if component.last_error}
        <details>
          <summary>{copy.diagnostics.showError}</summary>
          <p class="err">{component.last_error}</p>
        </details>
      {/if}
    </Notice>
  </div>
{/if}

<SubNav {items} />

{@render children()}

<style>
  .trouble {
    margin-bottom: var(--space-5);
  }
  summary {
    cursor: pointer;
    color: var(--link);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .err {
    margin-top: var(--space-2);
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
</style>
