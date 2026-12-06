<!--
  Weather Underground and PWS Weather: one account with a station ID and key per station, an
  interval. A connectivity failure is not a validation failure: an ID the service rejects
  still saves, and the state at the top says what the service answered.
-->
<script lang="ts">
  import FailureNotice from '$lib/components/FailureNotice.svelte';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { common, share as copy } from '$lib/copy';
  import { Field, PageHeader, Section, Status, Switch, Notice, toast } from '$lib/ui';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import ServiceState from '../../routes/share/ServiceState.svelte';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { worst } from '$lib/live/worst';

  interface Props {
    /** The `service` key: `wunderground` or `pwsweather`. */
    service: string;
    title: string;
    blurb: string;
    /** Below this the service is likely to refuse the upload -- a warning, never a block. */
    minimumIntervalSeconds: number;
  }

  let { service, title, blurb, minimumIntervalSeconds }: Props = $props();

  const view = $derived(config.service(service));

  let enabled = $state(false);
  let apiEndpoint = $state('');
  let interval = $state('');
  let pairings = $state<Record<string, string>>({});
  let keys = $state<Record<string, string>>({});
  /** The station keys in the order the last save sent them, so `stations[i]` errors land on
   * the right row. */
  let sent = $state<string[]>([]);
  let loadedFor = $state<string | null>(null);

  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let preview = $state<string | null>(null);

  $effect(() => {
    if (!config.value) void config.load();
  });

  // Reset the form when the configuration arrives or the service changes, and not on
  // every render: a form that re-reads its own fields from the server mid-edit discards
  // what the operator typed.
  $effect(() => {
    if (!view || loadedFor === `${service}:${config.generation}`) return;
    enabled = view.enabled;
    apiEndpoint = view.api_endpoint ?? '';
    interval = view.interval_seconds?.toString() ?? '';
    keys = {};
    pairings = Object.fromEntries(
      view.stations.map((p) => [p.station_key, p.remote_station_id ?? ''])
    );
    loadedFor = `${service}:${config.generation}`;
  });

  const parts = $derived(
    stream.components.filter((c) => c.id.startsWith(`${shortId(service)}:`))
  );
  const component = $derived(worst(parts));
  const stored = $derived(
    new Set(view?.stations.filter((p) => p.remote_station_key.is_set).map((p) => p.station_key))
  );

  /** The component id prefix for this service, as `mw-api-mgmt`'s vocabulary assigns it. */
  function shortId(name: string): string {
    return name === 'wunderground' ? 'wu' : name === 'pwsweather' ? 'pws' : name;
  }

  const intervalWarning = $derived.by(() => {
    const n = Number(interval);
    if (!interval || !Number.isFinite(n)) return undefined;
    return n < minimumIntervalSeconds
      ? copy.upload.intervalWarning(minimumIntervalSeconds)
      : undefined;
  });

  function build(): Schemas['ServiceInput'] {
    const stations = Object.entries(pairings)
      .filter(([, id]) => id !== '')
      .map(([station_key, remote_station_id]) => ({
        station_key,
        remote_station_id,
        // Omitted rather than emptied: no response ever returns a stored key, so an empty
        // box means "leave it alone", not "clear it".
        remote_station_key: keys[station_key] ? keys[station_key] : null
      }));
    sent = stations.map((p) => p.station_key);
    return {
      name: view?.name ?? service,
      enabled,
      api_endpoint: apiEndpoint === '' ? null : apiEndpoint,
      interval_seconds: interval === '' ? null : Number(interval),
      stations
    };
  }

  async function propose(e?: SubmitEvent) {
    e?.preventDefault();
    failure = null;
    preview = null;
    try {
      preview = previewSentence(
        await previewChange({ change: 'put_service', service, settings: build() })
      );
    } catch (e) {
      failure = asFailure(e);
    }
  }

  async function save() {
    busy = true;
    failure = null;
    try {
      const applied = unwrap(
        await api.PUT('/api/v1/services/{service}', {
          params: { path: { service } },
          body: build()
        })
      );
      saves.accept(applied);
      keys = {};
      await config.refresh();
      preview = null;
      toast('Saved.', 'success');
    } catch (e) {
      failure = asFailure(e);
    } finally {
      busy = false;
    }
  }

  const err = (path: string) => failure?.fields.get(path);
  const rowField = (key: string, field: string) => {
    const i = sent.indexOf(key);
    return i < 0 ? undefined : `stations[${i}].${field}`;
  };
  const rowErr = (key: string, field: string) => {
    const path = rowField(key, field);
    return path ? err(path) : undefined;
  };
  const shown = $derived([
    'api_endpoint',
    'interval_seconds',
    'stations',
    ...sent.flatMap((_, i) => [`stations[${i}].remote_station_id`, `stations[${i}].station_key`])
  ]);
</script>

<svelte:head><title>{title} · ModernWeather</title></svelte:head>

<PageHeader {title} description={blurb} back={{ href: '/share', label: copy.upload.back }}>
  {#snippet status()}
    {#if component}
      <StatusBadge badge={component.badge} state={component.state} sentence={component.sentence} />
    {:else}
      <Status tone="neutral" label={common.off} />
    {/if}
  {/snippet}
</PageHeader>

<ServiceState {parts} errorNote={copy.upload.rejectedNote} />

<form class="form" onsubmit={propose} novalidate>
  <Section title={copy.upload.globalSection}>
    <div class="fields">
      <Field copy={copy.fields.enabled}>
        {#snippet children({ id, describedBy })}
          <Switch {id} {describedBy} checked={enabled} onchange={(next) => (enabled = next)} />
        {/snippet}
      </Field>

      <Field
        copy={copy.fields.interval}
        error={err('interval_seconds') ?? intervalWarning}
      >
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            class="w-xs"
            type="number"
            min="1"
            value={interval}
            oninput={(e) => (interval = e.currentTarget.value)}
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>

      <Field copy={copy.fields.apiEndpoint} error={err('api_endpoint')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            type="url"
            bind:value={apiEndpoint}
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>
    </div>
  </Section>

  <Section title={copy.upload.perStationSection}>
    {#if config.stations.length === 0}
      <p class="muted">{copy.upload.noStations} <a href="/stations/new">{copy.upload.addStation}</a></p>
    {:else}
      <p class="muted hint">{copy.fields.stationId.hint} {copy.upload.stationKeyHint}</p>
      {#if err('stations')}<p class="row-error" role="alert">{err('stations')}</p>{/if}
      <div class="scroll">
        <table class="table">
          <thead>
            <tr>
              <th>{copy.upload.stationColumn}</th>
              <th>{copy.fields.stationId.label}</th>
              <th>{copy.upload.stationKeyColumn}</th>
            </tr>
          </thead>
          <tbody>
            {#each config.stations as station (station.key)}
              {@const idErr = rowErr(station.key, 'remote_station_id')}
              <tr>
                <td class="name">{station.name}</td>
                <td>
                  <input
                    class="w-sm"
                    value={pairings[station.key] ?? ''}
                    aria-label={copy.upload.stationIdFor(station.name)}
                    aria-invalid={idErr ? true : undefined}
                    oninput={(e) =>
                      (pairings = { ...pairings, [station.key]: e.currentTarget.value })}
                  />
                  {#if idErr}<p class="row-error">{idErr}</p>{/if}
                </td>
                <td>
                  <input
                    class="w-sm"
                    type="password"
                    autocomplete="off"
                    value={keys[station.key] ?? ''}
                    aria-label={copy.upload.stationKeyFor(station.name)}
                    oninput={(e) => (keys = { ...keys, [station.key]: e.currentTarget.value })}
                  />
                  {#if stored.has(station.key)}<p class="muted note">{copy.upload.keyStored}</p>{/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </Section>

  {#if failure}
    <FailureNotice {failure} {shown} />
  {/if}

  {#if preview}
    <Notice tone="neutral" role="status">
      {preview}
      {#snippet actions()}
        <div class="actions">
          <button type="button" class="btn btn-primary" onclick={save} disabled={busy}>
            {busy ? common.saving : common.save}
          </button>
          <button type="button" class="btn" onclick={() => (preview = null)}>{common.cancel}</button>
        </div>
      {/snippet}
    </Notice>
  {:else}
    <div class="actions">
      <button type="submit" class="btn btn-primary" disabled={busy}>{common.save}</button>
    </div>
  {/if}
</form>

<style>
  .fields {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
  }
  .hint {
    font-size: var(--text-sm);
    margin-bottom: var(--space-3);
  }
  .name {
    font-weight: 550;
    vertical-align: middle;
  }
  .note,
  .row-error {
    font-size: var(--text-sm);
    margin: var(--space-1) 0 0;
  }
  .row-error {
    font-weight: 600;
    color: var(--bad);
  }
</style>
