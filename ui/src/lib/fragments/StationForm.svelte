<!--
  The station form, for both add and edit. Type first, then only that type's fields
  (`$lib/live/stationform.ts` owns the table). Serial ports are picked from a list, not
  typed. A failed or missing test never blocks Save: a station that is not plugged in yet
  is a fine thing to save.

  Wind direction correction, latitude, longitude and altitude are always offered where the
  type has them: a wrong default silently skews every reading.
-->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import { untrack } from 'svelte';
  import { api, asFailure, unwrap, type ApiFailure } from '$lib/api/client';
  import type { Schemas } from '$lib/api/client';
  import {
    common,
    receivedFromPeer,
    referenceTemperatures,
    stationKinds,
    stations as copy
  } from '$lib/copy';
  import { config } from '$lib/live/config.svelte';
  import { shapeFor } from '$lib/live/stationform';
  import { Field, Notice, Section, Switch } from '$lib/ui';

  interface Props {
    /** Absent on a create. */
    station?: Schemas['StationView'] | null;
    busy?: boolean;
    failure?: ApiFailure | null;
    onsubmit: (input: Schemas['StationInput']) => void;
    /** Shown in place of Save while the page asks the operator to confirm. */
    confirm?: Snippet;
  }

  let { station = null, busy = false, failure = null, onsubmit, confirm }: Props = $props();

  const creating = $derived(station === null);

  // Seeded once: re-reading from the server while the operator types would discard their
  // edits. The edit route remounts this per station, which is what makes one seed correct.
  const seed = untrack(() => station);

  let kind = $state(seed?.kind ?? '');
  let name = $state(seed?.name ?? '');
  let key = $state(seed?.key ?? '');
  let collecting = $state(seed?.collecting ?? true);
  let transportKind = $state(seed?.transport.kind ?? '');
  let host = $state(seed?.transport.host ?? '');
  let port = $state(seed?.transport.port?.toString() ?? '');
  let device = $state(seed?.transport.device ?? '');
  let baud = $state(seed?.transport.baud?.toString() ?? '');
  let url = $state(seed?.transport.url ?? '');
  let mount = $state(seed?.transport.mount ?? '');
  // Transport fields with no control here, carried through: a `PUT` replaces the station,
  // so anything not sent is lost (for MQTT, `topic` is the whole connection).
  let topic = $state(seed?.transport.topic ?? '');
  let group = $state(seed?.transport.group ?? '');
  let tlsCa = $state(seed?.transport.tls_ca_path ?? '');
  let tlsCert = $state(seed?.transport.tls_cert_path ?? '');
  let tlsKey = $state(seed?.transport.tls_key_path ?? '');
  let method = $state(seed?.transport.method ?? '');
  let latitude = $state(seed?.latitude?.toString() ?? '');
  let longitude = $state(seed?.longitude?.toString() ?? '');
  let altitude = $state(seed?.altitude_m?.toString() ?? '');
  // A new station starts in this browser's zone: daily totals and the weather database need one.
  let timezone = $state(
    seed ? (seed.timezone ?? '') : (Intl.DateTimeFormat().resolvedOptions().timeZone ?? '')
  );
  let windCorrection = $state((seed?.wind_dir_correction_degrees ?? 0).toString());
  let snowBase = $state(seed?.snow_base_distance_mm?.toString() ?? '');
  // Inches, as typed and as the view hands back.
  let snowAdjustment = $state(seed?.snow_season_adjustment_in?.toString() ?? '');
  // Whether the operator typed in the box this visit -- see `build`.
  let snowAdjustmentTouched = $state(false);
  // Which season the stored amount counts toward, from the server; `ended` means it
  // counts toward nothing now.
  const storedSeason = seed?.snow_season_adjustment_season;
  const seasonNote =
    storedSeason === undefined || storedSeason === null
      ? 'inches'
      : storedSeason === 'ended'
        ? 'inches · that season has ended, so this no longer counts. Retype it or clear it.'
        : `inches · counting toward the ${storedSeason} season`;
  // The station whose thermometer the snowfall totals consult; empty is none.
  let snowRefStation = $state(seed?.snow_reference_temp_station ?? '');
  let snowRefMetric = $state(seed?.snow_reference_temp_metric ?? 'out_temp');
  // Every other station that is not itself a snow gauge -- and the stored choice, whatever
  // it is, so opening the form never changes it.
  const thermometerStations = $derived(
    config.stations.filter(
      (s) =>
        s.key !== (seed?.key ?? key) &&
        (s.kind !== 'snowgauge' || s.key === seed?.snow_reference_temp_station)
    )
  );
  let pollInterval = $state(seed?.poll_interval_seconds?.toString() ?? '');
  let sensorMapping = $state(seed?.sensor_mapping ?? '');
  let presentedKey = $state(seed?.presented_key ?? '');

  const shape = $derived(shapeFor(kind));

  // The add page opened directly has not loaded the other stations yet.
  $effect(() => {
    if (shape.snow && !config.value) void config.load();
  });

  // On a create, picking a type sets the connection that type uses. Tracked against the
  // type it was derived from (not emptiness), so switching Davis -> AirGradient re-derives.
  let derivedFor = $state<string | null>(null);
  $effect(() => {
    if (!creating || !kind || derivedFor === kind) return;
    derivedFor = kind;
    transportKind = shape.defaultTransport;
    baud = shape.defaultBaud ? String(shape.defaultBaud) : '';
  });

  let ports = $state<Schemas['SerialPort'][]>([]);
  let portsError = $state<string | null>(null);

  $effect(() => {
    if (shape.connection !== 'serial-or-network') return;
    void (async () => {
      try {
        const view = unwrap(await api.GET('/api/v1/system/serial-ports'));
        ports = view.ports;
        portsError = null;
      } catch (e) {
        ports = [];
        portsError = asFailure(e).summary;
      }
    })();
  });

  const portPath = (p: Schemas['SerialPort']) => p.stable_device ?? p.device;
  const storedPortMissing = $derived(
    device !== '' && ports.length > 0 && !ports.some((p) => portPath(p) === device)
  );

  // The browser's own IANA list; a browser without it gets a plain text field.
  const timezones = $derived.by(() => {
    try {
      return Intl.supportedValuesOf('timeZone');
    } catch {
      return [] as string[];
    }
  });

  function num(v: string): number | null {
    if (v.trim() === '') return null;
    const n = Number(v);
    return Number.isFinite(n) ? n : null;
  }

  const text = (e: Event) => (e.currentTarget as HTMLInputElement).value;

  function build(): Schemas['StationInput'] {
    return {
      // Sent only when touched: the amount is stamped with when it was entered, which
      // scopes it to a season. Omitted means "leave it and its season alone"; sent means
      // "entered now", even if it is the same number.
      ...(shape.snow
        ? snowAdjustmentTouched
          ? { snow_season_adjustment_in: num(snowAdjustment) }
          : {}
        : { snow_season_adjustment_in: null }),
      name,
      kind,
      identity_kind: station?.identity_kind ?? (shape.presentsIdentity ? 'from_query' : 'fixed'),
      key: creating ? key || undefined : undefined,
      collecting,
      latitude: shape.located ? num(latitude) : null,
      longitude: shape.located ? num(longitude) : null,
      altitude_m: shape.located ? num(altitude) : null,
      timezone: timezone || null,
      wind_dir_correction_degrees: shape.wind ? (num(windCorrection) ?? 0) : 0,
      snow_base_distance_mm: shape.snow ? num(snowBase) : null,
      // Always sent, unlike the adjustment: `null` is "None", and leaving it out would
      // keep whatever is stored.
      snow_reference_temp_station: shape.snow && snowRefStation ? snowRefStation : null,
      snow_reference_temp_metric: shape.snow && snowRefStation ? snowRefMetric : null,
      poll_interval_seconds: shape.polled ? num(pollInterval) : null,
      sensor_mapping: shape.sensorMapping ? sensorMapping || null : null,
      presented_key: shape.presentsIdentity ? presentedKey || null : null,
      transport: {
        kind: transportKind || null,
        host: host || null,
        port: num(port),
        device: device || null,
        baud: num(baud),
        url: url || null,
        mount: mount || null,
        // `streaming` belongs to `grpc_out` alone (the database refuses it on any other
        // transport). Use the STORED value: no current kind streams, so the shape's
        // `false` would rewrite a stored `1` on any save of an older row.
        streaming:
          transportKind === 'grpc_out' ? (station?.transport?.streaming ?? shape.streams) : null,
        // Carried, not offered: omitting them would null what is stored.
        topic: topic || null,
        group: group || null,
        method: method || null,
        tls_ca_path: tlsCa || null,
        tls_cert_path: tlsCert || null,
        tls_key_path: tlsKey || null
      }
    };
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    onsubmit(build());
  }

  const err = (path: string) => failure?.fields.get(path);
  const formId = $props.id();
</script>

<form class="station-form" onsubmit={submit} novalidate>
  {#if creating}
    <fieldset class="kinds">
      <legend>{copy.add.chooserTitle}</legend>
      <div class="rows">
        {#each stationKinds as option (option.kind)}
          <label class="kind" class:chosen={kind === option.kind}>
            <input
              type="radio"
              name="{formId}-kind"
              value={option.kind}
              checked={kind === option.kind}
              onchange={() => (kind = option.kind)}
            />
            <span class="what">
              <span class="label">{option.label}</span>
              <span class="how">{option.how}</span>
            </span>
          </label>
        {/each}
        <!-- Not a type: a received station is a pairing, so this row goes to where it is set up. -->
        <a class="kind link" href={receivedFromPeer.href}>
          <span class="arrow" aria-hidden="true">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14M13 6l6 6-6 6" /></svg>
          </span>
          <span class="what">
            <span class="label">{receivedFromPeer.label}</span>
            <span class="how">{receivedFromPeer.how}. {receivedFromPeer.note}</span>
          </span>
        </a>
      </div>
    </fieldset>
  {/if}

  {#if kind}
    <Section title={copy.settings.sections.identity}>
      <div class="form">
        <Field copy={copy.fields.name} required error={err('name')}>
          {#snippet children({ id, describedBy, invalid })}
            <input
              {id}
              class="w-md"
              bind:value={name}
              aria-describedby={describedBy}
              aria-invalid={invalid}
              autocomplete="off"
            />
          {/snippet}
        </Field>

        {#if creating}
          <Field copy={copy.fields.key} required error={err('key')}>
            {#snippet children({ id, describedBy, invalid })}
              <input
                {id}
                class="w-md"
                value={key}
                oninput={(e) => {
                  key = text(e).toLowerCase().replace(/[^a-z0-9-]/g, '');
                  e.currentTarget.value = key;
                }}
                aria-describedby={describedBy}
                aria-invalid={invalid}
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
              />
            {/snippet}
          </Field>
        {/if}

        <Field copy={copy.fields.collecting} required>
          {#snippet children({ id, describedBy })}
            <Switch
              {id}
              {describedBy}
              checked={collecting}
              onchange={(next) => (collecting = next)}
            />
          {/snippet}
        </Field>
      </div>
    </Section>

    <Section title={copy.settings.sections.connection}>
      <div class="form">
        {#if shape.connection === 'serial-or-network'}
          <Field copy={copy.fields.transport} required error={err('transport.kind')}>
            {#snippet children({ id, describedBy, invalid })}
              <select
                {id}
                class="w-sm"
                bind:value={transportKind}
                aria-describedby={describedBy}
                aria-invalid={invalid}
              >
                <option value="serial">By cable</option>
                <option value="tcp_out">Over the network</option>
              </select>
            {/snippet}
          </Field>
        {/if}

        {#if transportKind === 'serial'}
          <div class="form-row">
            <Field copy={copy.fields.device} required error={err('transport.device')}>
              {#snippet children({ id, describedBy, invalid })}
                {#if ports.length > 0}
                  <select
                    {id}
                    bind:value={device}
                    aria-describedby={describedBy}
                    aria-invalid={invalid}
                  >
                    <option value="" disabled>Choose a port</option>
                    {#if storedPortMissing}
                      <option value={device}>{device} (not plugged in)</option>
                    {/if}
                    {#each ports as p (portPath(p))}
                      <option value={portPath(p)}>
                        {p.description ? `${portPath(p)} — ${p.description}` : portPath(p)}
                      </option>
                    {/each}
                  </select>
                {:else}
                  <input
                    {id}
                    class="mono"
                    bind:value={device}
                    aria-describedby={describedBy}
                    aria-invalid={invalid}
                    placeholder="/dev/ttyUSB0"
                    autocomplete="off"
                    spellcheck="false"
                  />
                {/if}
              {/snippet}
            </Field>
            <Field copy={copy.fields.baud} required error={err('transport.baud')}>
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  class="w-sm"
                  type="number"
                  inputmode="numeric"
                  value={baud}
                  oninput={(e) => (baud = text(e))}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                />
              {/snippet}
            </Field>
          </div>
          {#if ports.length === 0}
            <p class="note">
              {portsError ?? copy.add.noSerialPorts}
              <button class="btn btn-quiet btn-sm" type="button" onclick={() => (transportKind = 'tcp_out')}>
                {copy.add.chooseNetworkInstead}
              </button>
            </p>
          {/if}
        {/if}

        {#if transportKind === 'tcp_out'}
          <div class="form-row host-port">
            <Field copy={copy.fields.host} required error={err('transport.host')}>
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  bind:value={host}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                  autocomplete="off"
                  autocapitalize="off"
                  spellcheck="false"
                />
              {/snippet}
            </Field>
            <Field copy={copy.fields.port} required error={err('transport.port')}>
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  class="w-xs"
                  type="number"
                  inputmode="numeric"
                  value={port}
                  oninput={(e) => (port = text(e))}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                />
              {/snippet}
            </Field>
          </div>
        {/if}

        {#if shape.connection === 'inbound'}
          <Field copy={copy.fields.mount} required error={err('transport.mount')}>
            {#snippet children({ id, describedBy, invalid })}
              <input
                {id}
                class="w-md mono"
                bind:value={mount}
                aria-describedby={describedBy}
                aria-invalid={invalid}
                autocomplete="off"
                spellcheck="false"
              />
            {/snippet}
          </Field>
        {/if}

        {#if transportKind === 'http_out' || transportKind === 'grpc_out' || transportKind === 'mqtt_sub'}
          <Field copy={copy.fields.url} required error={err('transport.url')}>
            {#snippet children({ id, describedBy, invalid })}
              <input
                {id}
                type="url"
                bind:value={url}
                aria-describedby={describedBy}
                aria-invalid={invalid}
                autocomplete="off"
                spellcheck="false"
              />
            {/snippet}
          </Field>
        {/if}

        {#if shape.polled}
          <Field copy={copy.fields.pollInterval} note="seconds" error={err('poll_interval_seconds')}>
            {#snippet children({ id, describedBy, invalid })}
              <input
                {id}
                class="w-xs"
                type="number"
                inputmode="numeric"
                min="1"
                value={pollInterval}
                oninput={(e) => (pollInterval = text(e))}
                aria-describedby={describedBy}
                aria-invalid={invalid}
              />
            {/snippet}
          </Field>
        {/if}

        {#if shape.presentsIdentity}
          <Field copy={copy.fields.presentedKey} error={err('presented_key')}>
            {#snippet children({ id, describedBy, invalid })}
              <input
                {id}
                class="w-md"
                bind:value={presentedKey}
                aria-describedby={describedBy}
                aria-invalid={invalid}
                autocomplete="off"
                spellcheck="false"
              />
            {/snippet}
          </Field>
        {/if}

        {#if shape.sensorMapping}
          <Field copy={copy.fields.sensorMapping} error={err('sensor_mapping')}>
            {#snippet children({ id, describedBy, invalid })}
              <input
                {id}
                bind:value={sensorMapping}
                aria-describedby={describedBy}
                aria-invalid={invalid}
                autocomplete="off"
                spellcheck="false"
              />
            {/snippet}
          </Field>
        {/if}
      </div>
    </Section>

    {#if shape.located}
      <Section title={copy.settings.sections.location}>
        <div class="form">
          <div class="form-row">
            <Field copy={copy.fields.latitude} error={err('latitude')}>
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  bind:value={latitude}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                  inputmode="decimal"
                  autocomplete="off"
                />
              {/snippet}
            </Field>
            <Field copy={copy.fields.longitude} error={err('longitude')}>
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  bind:value={longitude}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                  inputmode="decimal"
                  autocomplete="off"
                />
              {/snippet}
            </Field>
            <Field copy={copy.fields.altitude} note="metres" error={err('altitude_m')}>
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  bind:value={altitude}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                  inputmode="decimal"
                  autocomplete="off"
                />
              {/snippet}
            </Field>
          </div>
          <Field copy={copy.fields.timezone} error={err('timezone')}>
            {#snippet children({ id, describedBy, invalid })}
              <!-- input + datalist: searchable, labelled, and no extra bytes. -->
              <input
                {id}
                class="w-md"
                bind:value={timezone}
                aria-describedby={describedBy}
                aria-invalid={invalid}
                list={timezones.length > 0 ? `${formId}-tz` : undefined}
                autocomplete="off"
                spellcheck="false"
              />
              {#if timezones.length > 0}
                <datalist id={`${formId}-tz`}>
                  {#each timezones as zone (zone)}
                    <option value={zone}></option>
                  {/each}
                </datalist>
              {/if}
            {/snippet}
          </Field>
        </div>
      </Section>
    {/if}

    {#if shape.wind || shape.snow}
      <Section title={copy.settings.sections.calibration}>
        <div class="form">
          {#if shape.wind}
            <Field
              copy={copy.fields.windDirCorrection}
              note="degrees"
              error={err('wind_dir_correction_degrees')}
            >
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  class="w-xs"
                  type="number"
                  value={windCorrection}
                  oninput={(e) => (windCorrection = text(e))}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                />
              {/snippet}
            </Field>
          {/if}
          {#if shape.snow}
            <Field
              copy={copy.fields.snowBaseDistance}
              note="millimetres"
              error={err('snow_base_distance_mm')}
            >
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  class="w-xs"
                  type="number"
                  value={snowBase}
                  oninput={(e) => (snowBase = text(e))}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                />
              {/snippet}
            </Field>
            <Field
              copy={copy.fields.snowSeasonAdjustment}
              note={seasonNote}
              error={err('snow_season_adjustment_in')}
            >
              {#snippet children({ id, describedBy, invalid })}
                <input
                  {id}
                  class="w-xs"
                  type="number"
                  min="0"
                  step="0.1"
                  value={snowAdjustment}
                  oninput={(e) => {
                    snowAdjustment = text(e);
                    snowAdjustmentTouched = true;
                  }}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                />
              {/snippet}
            </Field>
            <Field
              copy={copy.fields.snowReferenceStation}
              error={err('snow_reference_temp_station')}
            >
              {#snippet children({ id, describedBy, invalid })}
                <select
                  {id}
                  class="w-sm"
                  bind:value={snowRefStation}
                  aria-describedby={describedBy}
                  aria-invalid={invalid}
                >
                  <option value="">{copy.thermometer.none}</option>
                  {#each thermometerStations as s (s.key)}
                    <option value={s.key}>{s.name}</option>
                  {/each}
                </select>
              {/snippet}
            </Field>
            {#if snowRefStation}
              <Field
                copy={copy.fields.snowReferenceMetric}
                error={err('snow_reference_temp_metric')}
              >
                {#snippet children({ id, describedBy, invalid })}
                  <select
                    {id}
                    class="w-sm"
                    bind:value={snowRefMetric}
                    aria-describedby={describedBy}
                    aria-invalid={invalid}
                  >
                    {#each referenceTemperatures as m (m.name)}
                      <option value={m.name}>{m.label}</option>
                    {/each}
                  </select>
                {/snippet}
              </Field>
            {/if}
          {/if}
        </div>
      </Section>
    {/if}

    <!-- Shown on every failure: some field paths have no control on this form to land on. -->
    {#if failure}
      <Notice tone="danger" title={failure.summary} role="alert">
        {#if failure.fields.size > 0}
          <ul class="errors">
            {#each [...failure.fields] as [field, message] (field)}
              <li>{message}</li>
            {/each}
          </ul>
        {/if}
      </Notice>
    {/if}

    <div class="foot">
      {#if confirm}
        {@render confirm()}
      {:else}
        <div class="actions">
          <button type="submit" class="btn btn-primary" disabled={busy || !name || !kind}>
            {busy ? common.saving : common.save}
          </button>
        </div>
      {/if}
    </div>
  {/if}
</form>

<style>
  .station-form {
    max-width: var(--form-max);
    display: flex;
    flex-direction: column;
    gap: var(--space-7);
  }
  .station-form :global(.section + .section) {
    margin-top: 0;
  }

  /* Type chooser: a list of large radio rows, not cards. */
  .kinds {
    border: 0;
    margin: 0;
    padding: 0;
    min-width: 0;
  }
  legend {
    padding: 0;
    margin-bottom: var(--space-3);
    font-size: var(--text-lg);
    font-weight: 650;
  }
  .rows {
    border-top: 1px solid var(--rule);
  }
  .kind {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-3);
    min-height: 44px;
    border-bottom: 1px solid var(--rule);
    cursor: pointer;
    color: var(--ink);
    transition: background 150ms var(--ease);
  }
  .kind:hover {
    background: var(--bg-hover);
    text-decoration: none;
  }
  .kind.chosen {
    background: var(--accent-soft);
  }
  .kind input {
    margin-top: 3px;
    flex: none;
  }
  .kind:has(input:focus-visible) {
    box-shadow: var(--focus);
    border-radius: var(--radius);
  }
  .what {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .label {
    font-weight: 600;
  }
  .how {
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .link .arrow {
    display: flex;
    width: 16px;
    height: 1.4em;
    align-items: center;
    color: var(--link);
    flex: none;
  }
  .link .label {
    color: var(--link);
  }

  .host-port {
    grid-template-columns: minmax(0, 1fr) 7rem;
  }
  @media (max-width: 480px) {
    .host-port {
      grid-template-columns: 1fr;
    }
  }

  .note {
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .foot {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .errors {
    margin: var(--space-1) 0 0;
    padding-left: 1.2em;
  }
</style>
