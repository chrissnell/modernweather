<!--
  Every service x station that readings go to, one table. Forecasts & alerts sit here too:
  the vendor is a detail on its own page, not the name of the feature.
-->
<script lang="ts">
  import { api, asFailure, unwrap, type Schemas } from '$lib/api/client';
  import { PageHeader, Status, Switch, toast } from '$lib/ui';
  import { common, destinations, share as copy } from '$lib/copy';
  import { stamp } from '$lib/format';
  import { config } from '$lib/live/config.svelte';
  import { saves } from '$lib/live/save.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import StatusBadge from '$lib/components/StatusBadge.svelte';

  $effect(() => {
    void config.load();
  });

  let busy = $state<string | null>(null);

  /** The forecast fetcher's parts, for the row that has no uploader behind it. */
  const forecastParts = $derived(stream.components.filter((c) => c.id.startsWith('aeris:')));

  function componentFor(service: string) {
    // The MQTT output's publisher holds the connection; its other parts do no sending.
    if (service === 'mqtt') return stream.components.filter((c) => c.id === 'mqtt:publish');
    const prefix = service === 'wunderground' ? 'wu' : service === 'pwsweather' ? 'pws' : service;
    return stream.components.filter((c) => c.id.startsWith(`${prefix}:`));
  }

  /** Home Assistant is not an upload service: its settings are `config.mqtt`. */
  function mqttRow(d: (typeof destinations)[number]) {
    const view = config.mqtt;
    return {
      key: d.service,
      label: d.label,
      summary: d.summary,
      href: d.href,
      setUp: Boolean(view),
      enabled: view?.enabled ?? false,
      toggles: false,
      stations: !view
        ? []
        : view.all_stations
          ? config.stations.map((s) => s.name)
          : view.stations.map((k) => config.station(k)?.name ?? k),
      parts: componentFor(d.service)
    };
  }

  /** One row group per service; the station cell repeats, the rest spans the group. */
  const rows = $derived([
    ...destinations.map((d) => {
      if (d.service === 'mqtt') return mqttRow(d);
      const view = config.service(d.service);
      return {
        key: d.service,
        label: d.label,
        summary: d.summary,
        href: d.href,
        setUp: view !== null && view !== undefined,
        enabled: view?.enabled ?? false,
        toggles: true,
        stations: (view?.stations ?? []).map(
          (p) => config.station(p.station_key)?.name ?? p.station_key
        ),
        parts: componentFor(d.service)
      };
    }),
    {
      key: 'forecasts',
      label: copy.index.forecastsLabel,
      summary: copy.index.forecastsSummary,
      href: copy.index.forecastsHref,
      setUp: Boolean(config.forecasts),
      enabled: config.forecasts?.enabled ?? false,
      toggles: false,
      stations: (config.forecasts?.stations ?? []).map((k) => config.station(k)?.name ?? k),
      parts: forecastParts
    }
  ]);

  const active = $derived(rows.filter((r) => r.setUp));
  const available = $derived(rows.filter((r) => !r.setUp));

  const severity = ['danger', 'warning', 'info', 'success', 'neutral'];

  /** The part that most needs attention speaks for the service. */
  function worst(parts: Schemas['ComponentView'][]) {
    return [...parts].sort(
      (a, b) => severity.indexOf(a.badge.tone) - severity.indexOf(b.badge.tone)
    )[0];
  }

  function lastSent(parts: Schemas['ComponentView'][]): string | null {
    const runs = parts.map((c) => c.schedule.last_run).filter((t): t is string => Boolean(t));
    return runs.length ? runs.reduce((a, b) => (Date.parse(a) > Date.parse(b) ? a : b)) : null;
  }

  async function toggle(service: string, enabled: boolean) {
    const view = config.service(service);
    if (!view) return;
    busy = service;
    try {
      const applied = unwrap(
        await api.PUT('/api/v1/services/{service}', {
          params: { path: { service } },
          body: {
            name: view.name,
            enabled,
            api_endpoint: view.api_endpoint,
            interval_seconds: view.interval_seconds,
            aprs_comment: view.aprs_comment,
            aprs_server: view.aprs_server,
            aprs_symbol_code: view.aprs_symbol_code,
            aprs_symbol_table: view.aprs_symbol_table,
            aprs_transport: view.aprs_transport,
            aprs_kiss_destination: view.aprs_kiss_destination,
            aprs_kiss_path: view.aprs_kiss_path,
            aprs_kiss_serial_baud: view.aprs_kiss_serial_baud,
            aprs_kiss_serial_device: view.aprs_kiss_serial_device,
            aprs_kiss_tcp_address: view.aprs_kiss_tcp_address,
            stations: view.stations.map((p) => ({
              station_key: p.station_key,
              remote_station_id: p.remote_station_id
            }))
          }
        })
      );
      saves.accept(applied);
      await config.refresh();
    } catch (e) {
      toast(asFailure(e).summary, 'danger');
    } finally {
      busy = null;
    }
  }
</script>

<svelte:head><title>{copy.index.title} · ModernWeather</title></svelte:head>

<PageHeader title={copy.index.title} description={copy.index.blurb} />

{#if active.length > 0}
<div class="scroll">
  <table class="table">
    <thead>
      <tr>
        <th scope="col">{copy.index.columns.destination}</th>
        <th scope="col">{copy.index.columns.station}</th>
        <th scope="col">{copy.index.columns.enabled}</th>
        <th scope="col">{copy.index.columns.status}</th>
        <th scope="col" class="end">{copy.index.columns.lastSent}</th>
      </tr>
    </thead>
    {#each active as row (row.key)}
      {@const span = Math.max(1, row.stations.length)}
      {@const top = worst(row.parts)}
      {@const sent = lastSent(row.parts)}
      <tbody>
          {#each row.stations.length ? row.stations : [null] as name, i (i)}
            <tr>
              {#if i === 0}
                <th scope="row" rowspan={span}>
                  <a class="rowlink" href={row.href}>{row.label}</a>
                </th>
              {/if}
              <td>
                {#if name}
                  {name}
                {:else}
                  <span class="dim">{common.none}</span>
                {/if}
              </td>
              {#if i === 0}
                <td rowspan={span}>
                  {#if row.toggles}
                    <label class="visually-hidden" for={`on-${row.key}`}>
                      {copy.index.toggleLabel(row.label)}
                    </label>
                    <Switch
                      id={`on-${row.key}`}
                      checked={row.enabled}
                      disabled={busy === row.key}
                      onchange={(next) => toggle(row.key, next)}
                    />
                  {:else}
                    {row.enabled ? common.on : common.off}
                  {/if}
                </td>
                <td rowspan={span}>
                  {#if top}
                    <StatusBadge badge={top.badge} state={top.state} />
                  {:else if !row.enabled}
                    <Status tone="neutral" label={common.off} />
                  {:else}
                    <span class="dim">—</span>
                  {/if}
                </td>
                <td rowspan={span} class="end">
                  {#if sent}
                    {stamp(sent)}
                  {:else}
                    <span class="dim">{common.never}</span>
                  {/if}
                </td>
              {/if}
            </tr>
          {/each}
      </tbody>
    {/each}
  </table>
</div>
{/if}

{#if available.length > 0}
  <section class="available" class:only={active.length === 0} aria-labelledby="avail-h">
    {#if active.length > 0}<h2 id="avail-h">{copy.index.notSetUpHeading}</h2>{:else}<h2 id="avail-h" class="visually-hidden">{copy.index.notSetUpHeading}</h2>{/if}
    <ul>
      {#each available as row (row.key)}
        <li>
          <div>
            <a class="name" href={row.href}>{row.label}</a>
            <p class="summary">{row.summary}</p>
          </div>
          <a class="btn btn-sm" href={row.href} aria-label={`${copy.index.setUp}: ${row.label}`}>{copy.index.setUp}</a>
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .available {
    margin-top: var(--space-7);
  }
  .available h2 {
    font-size: var(--text-sm);
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    padding-bottom: var(--space-2);
    border-bottom: 1px solid var(--rule-strong);
  }
  .available.only {
    margin-top: 0;
  }
  .available ul {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--rule);
  }
  .available h2 + ul {
    border-top: 0;
  }
  .available li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-5);
    padding: var(--space-4) 0;
    border-bottom: 1px solid var(--rule);
  }
  .available .name {
    color: var(--ink);
    font-weight: 600;
  }
  .summary {
    margin-top: 2px;
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .table th[scope='row'] {
    font-size: var(--text-md);
    color: var(--ink);
    padding: var(--space-3) var(--space-4) var(--space-3) 0;
    border-bottom: 1px solid var(--rule);
    vertical-align: top;
  }
</style>
