<!--
  APRS / CWOP keeps its own words (call sign, symbol, digipeater path): they are the words on
  the licence. Each station has its own call sign here; the passcode is worked out from it.
  A TNC serial port is exclusive, so pointing this at a port a station already uses is a
  save-time error on the field, from the server's plan.
-->
<script lang="ts">
  import FailureNotice from '$lib/components/FailureNotice.svelte';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import { common, destinations, share as copy } from '$lib/copy';
  import { Field, Notice, PageHeader, Section, Status, Switch, toast } from '$lib/ui';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import ServiceState from '../ServiceState.svelte';
  import { config } from '$lib/live/config.svelte';
  import { previewChange, previewSentence, saves } from '$lib/live/save.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { worst } from '$lib/live/worst';

  const SERVICE = 'aprs';
  const view = $derived(config.service(SERVICE));

  let enabled = $state(false);
  let symbolTable = $state('/');
  let symbolCode = $state('_');
  let comment = $state('');
  let interval = $state('');
  let transport = $state('aprs-is');
  let server = $state('');
  let kissDevice = $state('');
  let kissBaud = $state('');
  let kissTcp = $state('');
  let kissPath = $state('');
  let kissDestination = $state('');
  /** Station key -> call sign. A blank call sign means the station is not sent. */
  let pairings = $state<Record<string, string>>({});
  /** The station keys in the order the last save sent them, so `stations[i]` errors land on
   * the right row. */
  let sent = $state<string[]>([]);
  let loadedFor = $state<string | null>(null);

  let busy = $state(false);
  let failure = $state<ApiFailure | null>(null);
  let preview = $state<string | null>(null);
  let ports = $state<Schemas['SerialPort'][]>([]);

  $effect(() => {
    if (!config.value) void config.load();
  });

  $effect(() => {
    if (!view || loadedFor === `${config.generation}`) return;
    enabled = view.enabled;
    symbolTable = view.aprs_symbol_table ?? '/';
    symbolCode = view.aprs_symbol_code ?? '_';
    comment = view.aprs_comment ?? '';
    interval = view.interval_seconds?.toString() ?? '';
    transport = view.aprs_transport ?? 'aprs-is';
    server = view.aprs_server ?? '';
    kissDevice = view.aprs_kiss_serial_device ?? '';
    kissBaud = view.aprs_kiss_serial_baud?.toString() ?? '';
    kissTcp = view.aprs_kiss_tcp_address ?? '';
    kissPath = view.aprs_kiss_path ?? '';
    kissDestination = view.aprs_kiss_destination ?? '';
    pairings = Object.fromEntries(
      view.stations.map((p) => [p.station_key, p.remote_station_id ?? ''])
    );
    loadedFor = `${config.generation}`;
  });

  $effect(() => {
    if (transport !== 'kiss-serial') return;
    void (async () => {
      try {
        ports = unwrap(await api.GET('/api/v1/system/serial-ports')).ports;
      } catch {
        ports = [];
      }
    })();
  });

  const dest = destinations.find((d) => d.service === SERVICE)!;
  const parts = $derived(stream.components.filter((c) => c.id.startsWith('aprs:')));
  const component = $derived(worst(parts));

  const intervalWarning = $derived.by(() => {
    const n = Number(interval);
    if (!interval || !Number.isFinite(n)) return undefined;
    return n < 300 ? copy.aprs.intervalWarning : undefined;
  });

  function build(): Schemas['ServiceInput'] {
    const stations = Object.entries(pairings)
      .filter(([, c]) => c.trim() !== '')
      .map(([station_key, c]) => ({ station_key, remote_station_id: c.trim().toUpperCase() }));
    sent = stations.map((p) => p.station_key);
    return {
      name: view?.name ?? SERVICE,
      enabled,
      interval_seconds: interval === '' ? null : Number(interval),
      aprs_symbol_table: symbolTable || null,
      aprs_symbol_code: symbolCode || null,
      aprs_comment: comment || null,
      aprs_transport: transport,
      aprs_server: transport === 'aprs-is' ? server || null : null,
      aprs_kiss_serial_device: transport === 'kiss-serial' ? kissDevice || null : null,
      aprs_kiss_serial_baud:
        transport === 'kiss-serial' && kissBaud ? Number(kissBaud) : null,
      aprs_kiss_tcp_address: transport === 'kiss-tcp' ? kissTcp || null : null,
      aprs_kiss_path: kissPath || null,
      aprs_kiss_destination: kissDestination || null,
      stations
    };
  }

  async function propose(e?: SubmitEvent) {
    e?.preventDefault();
    failure = null;
    preview = null;
    try {
      preview = previewSentence(
        await previewChange({ change: 'put_service', service: SERVICE, settings: build() })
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
          params: { path: { service: SERVICE } },
          body: build()
        })
      );
      saves.accept(applied);
      await config.refresh();
      preview = null;
      toast('Saved.', 'success');
    } catch (e) {
      failure = asFailure(e);
    } finally {
      busy = false;
    }
  }

  const err = (p: string) => failure?.fields.get(p);
  const rowErr = (key: string) => {
    const i = sent.indexOf(key);
    return i < 0 ? undefined : err(`stations[${i}].remote_station_id`);
  };
  const shown = $derived([
    'aprs_comment',
    'aprs_kiss_destination',
    'aprs_kiss_path',
    'aprs_kiss_serial_baud',
    'aprs_kiss_serial_device',
    'aprs_kiss_tcp_address',
    'aprs_server',
    'aprs_symbol_code',
    'aprs_symbol_table',
    'interval_seconds',
    'stations',
    ...sent.map((_, i) => `stations[${i}].remote_station_id`)
  ]);
</script>

<svelte:head><title>{dest.label} · ModernWeather</title></svelte:head>

<PageHeader
  title={dest.label}
  description={dest.summary}
  back={{ href: '/share', label: copy.upload.back }}
>
  {#snippet status()}
    {#if component}
      <StatusBadge badge={component.badge} state={component.state} sentence={component.sentence} />
    {:else}
      <Status tone="neutral" label={common.off} />
    {/if}
  {/snippet}
</PageHeader>

<ServiceState {parts} />

<form class="form" onsubmit={propose} novalidate>
  <Section title={copy.aprs.beaconSection}>
    <div class="fields">
      <Field copy={copy.fields.enabled}>
        {#snippet children({ id, describedBy })}
          <Switch {id} {describedBy} checked={enabled} onchange={(n) => (enabled = n)} />
        {/snippet}
      </Field>

      <Field
        copy={copy.fields.beaconInterval}
        error={err('interval_seconds') ?? intervalWarning}
      >
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            class="w-xs"
            type="number"
            min="1"
            placeholder={transport === 'aprs-is' ? '300' : undefined}
            value={interval}
            oninput={(e) => (interval = e.currentTarget.value)}
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>

      <div class="form-row">
        <Field copy={copy.fields.symbolTable} error={err('aprs_symbol_table')}>
          {#snippet children({ id, describedBy, invalid })}
            <input
              {id}
              class="w-xs code"
              bind:value={symbolTable}
              aria-describedby={describedBy}
              aria-invalid={invalid}
              maxlength={1}
            />
          {/snippet}
        </Field>
        <Field copy={copy.fields.symbolCode} error={err('aprs_symbol_code')}>
          {#snippet children({ id, describedBy, invalid })}
            <input
              {id}
              class="w-xs code"
              bind:value={symbolCode}
              aria-describedby={describedBy}
              aria-invalid={invalid}
              maxlength={1}
            />
          {/snippet}
        </Field>
      </div>

      <Field copy={copy.fields.comment} error={err('aprs_comment')}>
        {#snippet children({ id, describedBy, invalid })}
          <input
            {id}
            bind:value={comment}
            aria-describedby={describedBy}
            aria-invalid={invalid}
          />
        {/snippet}
      </Field>
    </div>
  </Section>

  <Section title={copy.aprs.transportSection}>
    <div class="fields">
      <fieldset class="choice">
        <legend class="visually-hidden">{copy.fields.aprsTransport.label}</legend>
        {#each copy.aprs.transports as t (t.value)}
          <label class="radio">
            <input type="radio" name="transport" value={t.value} bind:group={transport} />
            <span><span class="rl">{t.label}</span><span class="rh">{t.hint}</span></span>
          </label>
        {/each}
      </fieldset>

      {#if transport === 'aprs-is'}
        <Field copy={copy.fields.aprsServer} error={err('aprs_server')}>
          {#snippet children({ id, describedBy, invalid })}
            <input
              {id}
              class="w-md"
              placeholder="noam.aprs2.net:14580"
              bind:value={server}
              aria-describedby={describedBy}
              aria-invalid={invalid}
            />
          {/snippet}
        </Field>
      {:else}
        {#if transport === 'kiss-serial'}
          <div class="form-row">
            <Field copy={copy.fields.kissSerialDevice} error={err('aprs_kiss_serial_device')}>
              {#snippet children({ id, describedBy, invalid })}
                {#if ports.length > 0}
                  <select
                    {id}
                    bind:value={kissDevice}
                    aria-describedby={describedBy}
                    aria-invalid={invalid}
                  >
                    {#if !kissDevice}
                      <option value="" disabled>{copy.aprs.choosePort}</option>
                    {:else if !ports.some((p) => (p.stable_device ?? p.device) === kissDevice)}
                      <option value={kissDevice}>{kissDevice}</option>
                    {/if}
                    {#each ports as p (p.stable_device ?? p.device)}
                      <option value={p.stable_device ?? p.device}>
                        {p.description
                          ? `${p.stable_device ?? p.device} — ${p.description}`
                          : (p.stable_device ?? p.device)}
                      </option>
                    {/each}
                  </select>
                {:else}
                  <input
                    {id}
                    class="code"
                    bind:value={kissDevice}
                    aria-describedby={describedBy}
                    aria-invalid={invalid}
                  />
                {/if}
              {/snippet}
            </Field>
            <Field copy={copy.fields.kissSerialBaud} error={err('aprs_kiss_serial_baud')}>
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  class="w-xs"
                  type="number"
                  min="1"
                  value={kissBaud}
                  oninput={(e) => (kissBaud = e.currentTarget.value)}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                />
              {/snippet}
            </Field>
          </div>
        {:else}
          <Field copy={copy.fields.kissTcpAddress} error={err('aprs_kiss_tcp_address')}>
            {#snippet children({ id, describedBy, invalid })}
              <input
                {id}
                class="w-md"
                bind:value={kissTcp}
                aria-describedby={describedBy}
                aria-invalid={invalid}
              />
            {/snippet}
          </Field>
        {/if}
        <div class="form-row">
          <Field copy={copy.fields.kissPath} error={err('aprs_kiss_path')}>
            {#snippet children({ id, describedBy, invalid })}
              <input
                {id}
                bind:value={kissPath}
                aria-describedby={describedBy}
                aria-invalid={invalid}
              />
            {/snippet}
          </Field>
          <Field copy={copy.fields.kissDestination} error={err('aprs_kiss_destination')}>
            {#snippet children({ id, describedBy, invalid })}
              <input
                {id}
                bind:value={kissDestination}
                aria-describedby={describedBy}
                aria-invalid={invalid}
              />
            {/snippet}
          </Field>
        </div>
      {/if}
    </div>
  </Section>

  <Section title={copy.upload.perStationSection}>
    {#if config.stations.length === 0}
      <p class="muted">{copy.upload.noStations} <a href="/stations/new">{copy.upload.addStation}</a></p>
    {:else}
      <p class="muted hint">{copy.aprs.callsignHint} {copy.aprs.blankNotSent}</p>
      {#if err('stations')}<p class="row-error" role="alert">{err('stations')}</p>{/if}
      <div class="scroll">
        <table class="table">
          <thead>
            <tr>
              <th>{copy.upload.stationColumn}</th>
              <th>{copy.fields.callsign.label}</th>
            </tr>
          </thead>
          <tbody>
            {#each config.stations as station (station.key)}
              {@const rowError = rowErr(station.key)}
              <tr>
                <td class="name">{station.name}</td>
                <td>
                  <input
                    class="w-sm code callsign"
                    value={pairings[station.key] ?? ''}
                    aria-label={copy.aprs.callsignFor(station.name)}
                    aria-invalid={rowError ? true : undefined}
                    autocomplete="off"
                    spellcheck="false"
                    oninput={(e) =>
                      (pairings = { ...pairings, [station.key]: e.currentTarget.value })}
                  />
                  {#if rowError}<p class="row-error">{rowError}</p>{/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </Section>

  {#if failure}
    <!-- Always, even with field errors: a serial-port conflict names a path this form has
         no control for, and hiding the summary would make Save look like it did nothing. -->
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
  .choice {
    border: 0;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .radio {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    cursor: pointer;
    min-height: 24px;
  }
  .radio input {
    margin-top: 3px;
    flex: none;
  }
  .rl {
    font-weight: 600;
  }
  .rh {
    margin-left: 8px;
    color: var(--ink-2);
    font-size: var(--text-sm);
  }
  .code {
    font-family: var(--font-mono);
  }
  /* Shown upper-case as typed; `build()` upper-cases what is sent. */
  .callsign {
    text-transform: uppercase;
  }
  .name {
    font-weight: 550;
  }
  .table td {
    vertical-align: middle;
  }
  .hint {
    font-size: var(--text-sm);
    margin-bottom: var(--space-3);
  }
  .row-error {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--bad);
    margin: var(--space-1) 0 0;
  }
</style>
