<!--
  The System index: one row per page with its current state, so this is a route rather
  than a redirect. The admin port and certificate live under Advanced.
-->
<script lang="ts">
  import { common, system as copy } from '$lib/copy';
  import { duration, stamp } from '$lib/format';
  import { session } from '$lib/live/session.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { api, asFailure, unwrap } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { PageHeader, Status } from '$lib/ui';

  let info = $state<Schemas['SystemInfoView'] | null>(null);

  $effect(() => {
    void (async () => {
      try {
        info = unwrap(await api.GET('/api/v1/system/info'));
      } catch (e) {
        void asFailure(e);
      }
    })();
  });

  const attention = $derived(
    stream.components.filter((c) => c.state === 'failed' || c.state === 'backoff').length
  );

  function statusFor(href: string): string {
    switch (href) {
      case '/system/activity':
        // Rows arrive only while the log is open, so a count here would read as zero.
        return '';
      case '/system/diagnostics':
        return attention === 0
          ? 'Nothing needs attention.'
          : `${attention} ${attention === 1 ? 'thing needs' : 'things need'} attention.`;
      case '/system/machine':
        return info
          ? `Version ${info.version}, running for ${duration(info.uptime_seconds)}.`
          : common.loading;
      case '/system/administrator':
        return session.username ? `Signed in as ${session.username}.` : common.unknown;
      case '/system/advanced':
        return '';
      default:
        return '';
    }
  }
</script>

<svelte:head><title>{copy.index.title} · RemoteWeather</title></svelte:head>

<PageHeader title={copy.index.title} />

<ul class="rows">
  {#each copy.index.sections as section (section.href)}
    <li>
      <div class="name">
        <a href={section.href}>{section.label}</a>
        <span class="summary">{section.summary}</span>
      </div>
      <div class="state">
        {#if section.href === '/system/diagnostics' && attention > 0}
          <Status
            tone={stream.components.some((c) => c.state === 'failed') ? 'danger' : 'warning'}
            label={statusFor(section.href)}
          />
        {:else}
          {statusFor(section.href)}
        {/if}
      </div>
    </li>
  {/each}
</ul>

{#if info}
  <p class="dim started">Started {stamp(info.started_at)}.</p>
{/if}

<style>
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
    max-width: 960px;
    border-top: 1px solid var(--rule);
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: var(--space-2) var(--space-5);
    align-items: baseline;
    padding: var(--space-3) 0;
    border-bottom: 1px solid var(--rule);
  }
  .name a {
    font-weight: 600;
  }
  .summary {
    display: block;
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .state {
    color: var(--ink-2);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .started {
    margin-top: var(--space-4);
  }
  @media (max-width: 720px) {
    li {
      grid-template-columns: 1fr;
    }
  }
</style>
