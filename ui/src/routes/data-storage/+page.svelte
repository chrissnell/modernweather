<!-- Storage: where readings are kept and who else gets them, one row each. -->
<script lang="ts">
  import { common, storage as copy } from '$lib/copy';
  import { config } from '$lib/live/config.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { PageHeader, Status } from '$lib/ui';

  $effect(() => {
    void config.load();
  });

  const rows = $derived([
    {
      href: '/data-storage/database',
      label: copy.index.database,
      summary: copy.index.databaseSummary,
      component: stream.components.find((c) => c.id.startsWith('db:') || c.id.startsWith('writer:')),
      // The database is the one every install needs, so its absence is a warning, not "Off".
      missing: config.storage === null
    },
    {
      href: '/data-storage/send',
      label: copy.index.send,
      summary: copy.index.sendSummary,
      component: stream.components.find((c) => c.id.startsWith('uplink:')),
      missing: false
    },
    {
      href: '/data-storage/receive',
      label: copy.index.receive,
      summary: copy.index.receiveSummary,
      component: stream.components.find((c) => c.id.startsWith('ingest:')),
      missing: false
    }
  ]);
</script>

<svelte:head><title>{copy.index.title} · ModernWeather</title></svelte:head>

<PageHeader title={copy.index.title} description={copy.index.blurb} />

<ul class="rows">
  {#each rows as row (row.href)}
    <li>
      <div class="what">
        <a class="name" href={row.href}>{row.label}</a>
        <p class="summary">{row.summary}</p>
      </div>
      <div class="state">
        {#if row.component}
          <StatusBadge badge={row.component.badge} state={row.component.state} />
        {:else if row.missing}
          <Status tone="warning" label={copy.index.databaseMissing} />
        {:else}
          <Status tone="neutral" label={common.off} />
        {/if}
      </div>
      <a class="btn btn-sm" href={row.href} aria-label={`${row.missing ? copy.index.setUp : copy.index.open}: ${row.label}`}>
        {row.missing ? copy.index.setUp : copy.index.open}
      </a>
    </li>
  {/each}
</ul>

<style>
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--rule-strong);
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 11rem auto;
    align-items: center;
    gap: var(--space-5);
    padding: var(--space-4) 0;
    border-bottom: 1px solid var(--rule);
  }
  .name {
    color: var(--ink);
    font-weight: 600;
  }
  .summary {
    margin-top: 2px;
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  @media (max-width: 720px) {
    li {
      grid-template-columns: minmax(0, 1fr) auto;
      gap: var(--space-2) var(--space-4);
    }
    .state {
      grid-column: 1;
      grid-row: 2;
    }
    .btn {
      grid-column: 2;
      grid-row: 1 / span 2;
    }
  }
</style>
