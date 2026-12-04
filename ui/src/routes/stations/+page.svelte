<!--
  The station list. "Collecting readings" is a saved setting like any other: turning it off
  is previewed and confirmed (it stops things), turning it on is not.
  Stations received from a peer are listed too, read-only.
-->
<script lang="ts">
  import { api, asFailure, unwrap } from '$lib/api/client';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import { common, stations as copy } from '$lib/copy';
  import { shortAgo } from '$lib/format';
  import { config } from '$lib/live/config.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import { Dialog, Empty, PageHeader, Switch, toast } from '$lib/ui';

  $effect(() => {
    void config.load();
  });

  let busy = $state<string | null>(null);

  // The station being turned off, with the preview's consequence. The dialog is open while set.
  let confirmOpen = $state(false);
  let confirmOff = $state<{ key: string; name: string; sentence: string } | null>(null);
  let confirming = $state<string | null>(null);

  async function ask(key: string, name: string) {
    confirming = key;
    try {
      const sentence = previewSentence(
        await previewChange({ change: 'put_station', key, station: toInput(key, false) })
      );
      confirmOff = { key, name, sentence };
    } catch (e) {
      // No preview is not a reason to refuse the change, but it is a reason not to guess.
      confirmOff = { key, name, sentence: asFailure(e).summary };
    } finally {
      confirming = null;
    }
    confirmOpen = true;
  }

  function componentFor(key: string) {
    return stream.components.find(
      (c) => c.display.section === 'stations' && c.id.endsWith(`:${key}`)
    );
  }

  async function toggle(key: string, collecting: boolean) {
    confirmOpen = false;
    busy = key;
    try {
      const applied = unwrap(
        await api.PUT('/api/v1/stations/{key}', {
          params: { path: { key } },
          body: { ...toInput(key, collecting), collecting }
        })
      );
      saves.accept(applied);
      await config.refresh();
      // Says what was asked for; the shell's banner reports whether it took.
      toast(
        collecting ? 'Collecting readings.' : 'Stopped collecting readings.',
        collecting ? 'success' : 'info'
      );
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    } finally {
      busy = null;
    }
  }

  /**
   * A `PUT` replaces the station, so the switch sends the rest of it back -- built from the
   * shared configuration, so it cannot revert a field edited in another tab.
   */
  function toInput(key: string, collecting: boolean) {
    const s = config.station(key);
    if (!s) throw new Error(`no station ${key}`);
    return {
      name: s.name,
      kind: s.kind,
      identity_kind: s.identity_kind,
      collecting,
      latitude: s.latitude,
      longitude: s.longitude,
      altitude_m: s.altitude_m,
      timezone: s.timezone,
      wind_dir_correction_degrees: s.wind_dir_correction_degrees,
      snow_base_distance_mm: s.snow_base_distance_mm,
      poll_interval_seconds: s.poll_interval_seconds,
      aprs_callsign: s.aprs_callsign,
      sensor_mapping: s.sensor_mapping,
      presented_key: s.presented_key,
      transport: {
        kind: s.transport.kind,
        host: s.transport.host,
        port: s.transport.port,
        device: s.transport.device,
        baud: s.transport.baud,
        method: s.transport.method,
        url: s.transport.url,
        topic: s.transport.topic,
        group: s.transport.group,
        mount: s.transport.mount,
        streaming: s.transport.streaming,
        tls_ca_path: s.transport.tls_ca_path,
        tls_cert_path: s.transport.tls_cert_path,
        tls_key_path: s.transport.tls_key_path
      }
    };
  }
</script>

<svelte:head><title>{copy.list.title} · ModernWeather</title></svelte:head>

<PageHeader title={copy.list.title}>
  {#snippet actions()}
    {#if config.stations.length > 0}
      <a class="btn btn-primary" href="/stations/new">{copy.list.addButton}</a>
    {/if}
  {/snippet}
</PageHeader>

{#if config.stations.length === 0}
  <Empty title={copy.list.empty.heading} body={copy.list.empty.body}>
    {#snippet action()}
      <a class="btn btn-primary" href="/stations/new">{copy.list.empty.action}</a>
    {/snippet}
  </Empty>
{:else}
  <div class="scroll">
    <table class="table">
      <thead>
        <tr>
          <th>{copy.list.columns.name}</th>
          <th>{copy.list.columns.status}</th>
          <th>{copy.list.columns.collecting}</th>
          <th class="num">{copy.list.columns.lastReading}</th>
        </tr>
      </thead>
      <tbody>
        {#each config.stations as station (station.key)}
          {@const component = componentFor(station.key)}
          {@const reading = stream.readings[station.key]}
          {@const received = station.kind === 'grpcreceiver'}
          {@const switchId = `collect-${station.key}`}
          <tr>
            <td>
              <a class="rowlink" href={`/stations/${station.key}`}>{station.name}</a>
              <span class="sub">
                {received
                  ? copy.list.receivedFrom(station.transport.host ?? 'a peer')
                  : station.kind_display}
              </span>
            </td>
            <td>
              {#if component}
                <StatusBadge badge={component.badge} state={component.state} live={Boolean(reading)} />
              {:else if received}
                <span class="dim">{copy.list.receivedNote}</span>
              {:else}
                <span class="dim">{common.unknown}</span>
              {/if}
            </td>
            <td>
              <!-- The label is hidden so brushing words in a table cell cannot stop a station. -->
              <label class="visually-hidden" for={switchId}>
                {copy.list.columns.collecting} for {station.name}
              </label>
              <Switch
                id={switchId}
                checked={station.collecting}
                disabled={busy === station.key || confirming === station.key}
                onchange={(next) =>
                  next ? toggle(station.key, true) : ask(station.key, station.name)}
              />
            </td>
            <td class="num">{reading ? shortAgo(reading.ts, stream.now) : '—'}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}

<Dialog role="alertdialog" bind:open={confirmOpen} title={copy.list.stopTitle} onclose={() => (confirmOff = null)}>
  <p>{copy.list.stopBody(confirmOff?.name ?? '')}</p>
  {#if confirmOff}
    <p class="consequence">{confirmOff.sentence}</p>
  {/if}
  {#snippet actions()}
    <button type="button" class="btn" onclick={() => (confirmOpen = false)}>{common.cancel}</button>
    <button
      type="button"
      class="btn btn-danger"
      onclick={() => confirmOff && toggle(confirmOff.key, false)}
    >
      {copy.list.stopConfirm}
    </button>
  {/snippet}
</Dialog>

<style>
  .consequence {
    margin-top: var(--space-2);
    color: var(--ink-2);
  }
</style>
