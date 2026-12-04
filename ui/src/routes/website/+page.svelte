<!-- The websites this machine serves. -->
<script lang="ts">
  import { goto } from '$app/navigation';
  import { api, asFailure, unwrap } from '$lib/api/client';
  import { common, website as copy } from '$lib/copy';
  import { config } from '$lib/live/config.svelte';
  import { saves } from '$lib/live/save.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { Empty, PageHeader, toast } from '$lib/ui';

  $effect(() => {
    void config.load();
  });

  let busy = $state(false);

  function componentFor(id: number) {
    return stream.components.find(
      (c) => c.display.section === 'website' && c.id.endsWith(`:${id}`)
    );
  }

  /** Adding a site creates one with a default name and opens its settings. */
  async function add() {
    busy = true;
    try {
      const applied = unwrap(
        await api.POST('/api/v1/websites', { body: { name: 'My weather website' } })
      );
      saves.accept(applied);
      await config.refresh();
      const created = config.websites[config.websites.length - 1];
      if (created) await goto(`/website/${created.id}`);
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    } finally {
      busy = false;
    }
  }
</script>

<svelte:head><title>{copy.index.title} · RemoteWeather</title></svelte:head>

<PageHeader title={copy.index.title} description={copy.index.blurb}>
  {#snippet actions()}
    {#if config.websites.length > 0}
      <button class="btn btn-primary" type="button" onclick={add} disabled={busy}>
        {copy.index.addButton}
      </button>
    {/if}
  {/snippet}
</PageHeader>

{#if config.websites.length === 0}
  <Empty title={copy.index.empty.heading} body={copy.index.empty.body}>
    {#snippet action()}
      <button class="btn btn-primary" type="button" onclick={add} disabled={busy}>
        {copy.index.addButton}
      </button>
    {/snippet}
  </Empty>
{:else}
  <div class="scroll">
    <table class="table">
      <thead>
        <tr>
          <th>{copy.index.columns.name}</th>
          <th>{copy.index.columns.station}</th>
          <th>{copy.index.columns.status}</th>
          <th>{copy.index.columns.certificate}</th>
        </tr>
      </thead>
      <tbody>
        {#each config.websites as site (site.id)}
          {@const component = componentFor(site.id)}
          <tr>
            <td>
              <a class="rowlink" href={`/website/${site.id}`}>{site.name}</a>
              <span class="sub">{site.hostname || copy.index.noAddress}</span>
            </td>
            <td>
              {#if site.primary_station_key}
                {config.station(site.primary_station_key)?.name ?? site.primary_station_key}
              {:else}
                <span class="dim">{common.none}</span>
              {/if}
            </td>
            <td>
              {#if component}
                <StatusBadge badge={component.badge} state={component.state} />
              {:else}
                <span class="dim">{common.unknown}</span>
              {/if}
            </td>
            <td>
              {#if site.tls_cert_path}
                <a href={`/website/${site.id}/certificate`}>{copy.index.certSet}</a>
              {:else}
                <a class="dim" href={`/website/${site.id}/certificate`}>{copy.index.certNotSet}</a>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}

<style>
</style>
