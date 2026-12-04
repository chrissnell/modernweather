<!-- This machine: version, uptime, addresses and the serial ports present. -->
<script lang="ts">
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { common, system as copy } from '$lib/copy';
  import { duration, stamp } from '$lib/format';
  import { config } from '$lib/live/config.svelte';
  import { Notice, PageHeader, Spinner } from '$lib/ui';

  let info = $state<Schemas['SystemInfoView'] | null>(null);
  let ports = $state<Schemas['SerialPort'][]>([]);
  let failure = $state<ApiFailure | null>(null);

  $effect(() => {
    void config.load();
    void (async () => {
      try {
        info = unwrap(await api.GET('/api/v1/system/info'));
      } catch (e) {
        failure = asFailure(e);
      }
      try {
        ports = unwrap(await api.GET('/api/v1/system/serial-ports')).ports;
      } catch (e) {
        // A `/dev` that cannot be listed is its own failure and is not the page's: the
        // version and the uptime above are still worth showing.
        failure ??= asFailure(e);
      }
    })();
  });

  const listener = $derived(config.listener);
</script>

<svelte:head><title>{copy.machine.title} · RemoteWeather</title></svelte:head>

<PageHeader title={copy.machine.title} />

{#if failure}
  <div class="fail"><Notice tone="danger" role="alert" title={failure.summary} /></div>
{/if}

{#if info}
  <dl class="facts">
    <dt>{copy.machine.rows.version}</dt>
    <dd>{info.version}</dd>
    <dt>{copy.machine.rows.target}</dt>
    <dd>{info.target}</dd>
    <dt>{copy.machine.rows.hostname}</dt>
    <dd>{info.hostname}</dd>
    <dt>{copy.machine.rows.os}</dt>
    <dd>{info.os}</dd>
    <dt>{copy.machine.rows.started}</dt>
    <dd>{stamp(info.started_at)}</dd>
    <dt>{copy.machine.rows.uptime}</dt>
    <dd>{duration(info.uptime_seconds)}</dd>
    <dt>{copy.machine.rows.pid}</dt>
    <dd>{info.pid}</dd>
    {#if listener}
      <dt>{copy.machine.rows.listening}</dt>
      <dd>
        <ul class="plain">
          <li>
            Website <code>{listener.listen_addr}:{listener.http_port}</code>{#if listener.https_port}
              , <code>{listener.listen_addr}:{listener.https_port}</code>{/if}
          </li>
          <li>
            Admin <code>{listener.management_bound_addr}:{listener.management_port}</code>
          </li>
          <li>Peers <code>{listener.grpc_port}</code></li>
        </ul>
      </dd>
    {/if}
    <dt>{copy.machine.rows.serialPorts}</dt>
    <dd>
      {#if ports.length === 0}
        <span class="muted">{copy.machine.noSerialPorts}</span>
      {:else}
        <ul class="plain">
          {#each ports as port (port.device)}
            <li>
              <code>{port.stable_device ?? port.device}</code>
              {#if port.description}<span class="muted"> {port.description}</span>{/if}
            </li>
          {/each}
        </ul>
      {/if}
    </dd>
  </dl>
{:else if !failure}
  <p class="loading muted"><Spinner /> {common.loading}</p>
{/if}

<style>
  .fail {
    margin-bottom: var(--space-5);
    max-width: var(--form-max);
  }
  .facts {
    max-width: 760px;
  }
  .plain {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .loading {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
