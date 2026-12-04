<!--
  Station status: live readings from the event stream. If nothing arrives within 60 seconds
  of opening, the panel says what to check instead of spinning forever.
-->
<script lang="ts">
  import { page } from '$app/state';
  import { common, stations as copy } from '$lib/copy';
  import { ago, compass, measure, stamp } from '$lib/format';
  import { config } from '$lib/live/config.svelte';
  import { stream } from '$lib/sse/stream.svelte';
  import { isStale } from '$lib/sse/machine';
  import { api, asFailure, unwrap, type Schemas } from '$lib/api/client';
  import StatusBadge from '$lib/components/StatusBadge.svelte';
  import ScheduleLine from '$lib/components/ScheduleLine.svelte';
  import { Notice, Section, Spinner, StatusMark } from '$lib/ui';

  const key = $derived(page.params.key ?? '');
  const station = $derived(config.station(key));
  const reading = $derived(stream.readings[key]);
  const stale = $derived(isStale(stream.state));

  const component = $derived(
    stream.components.find((c) => c.display.section === 'stations' && c.id.endsWith(`:${key}`))
  );

  // Measured from when this page opened: "nothing since you started looking".
  const openedAt = Date.now();
  const waitedLongEnough = $derived(!reading && stream.now - openedAt > 60_000);

  // What the snow gauge itself reports, read on open (not polled): the gauge serves few
  // connections and its calibration rarely changes. "Read it again" covers just after one.
  let device = $state<Schemas['GaugeDeviceView'] | null>(null);
  let deviceError = $state<string | null>(null);
  let deviceLoading = $state(false);

  async function readDevice(): Promise<void> {
    deviceLoading = true;
    try {
      device = unwrap(
        await api.GET('/api/v1/stations/{key}/device', { params: { path: { key } } })
      );
      deviceError = null;
    } catch (e) {
      device = null;
      deviceError = asFailure(e).summary;
    } finally {
      deviceLoading = false;
    }
  }

  $effect(() => {
    if (station?.kind === 'snowgauge' && device === null && deviceError === null && !deviceLoading) {
      void readDevice();
    }
  });
</script>

<Section title={copy.status.livePanelHeading}>
  {#snippet actions()}
    <span class="when">
      {#if reading}
        <StatusMark tone={stale ? 'neutral' : 'success'} size={9} />
        {stale ? common.offline : copy.status.lastReading(ago(reading.ts, stream.now))}
      {/if}
    </span>
  {/snippet}

  {#if component}
    <p class="state">
      <StatusBadge
        badge={component.badge}
        state={component.state}
        live={Boolean(reading) && !stale}
        sentence={component.sentence}
      />
    </p>
  {/if}

  {#if reading}
    <dl class="readings" class:stale>
      <div><dt>Temperature</dt><dd>{measure(reading.temperature_f, '°F')}</dd></div>
      <div><dt>Humidity</dt><dd>{measure(reading.humidity_pct, '%', 0)}</dd></div>
      <div><dt>Pressure</dt><dd>{measure(reading.barometer_inhg, 'inHg', 2)}</dd></div>
      <div>
        <dt>Wind</dt>
        <dd>
          {measure(reading.wind_speed_mph, 'mph', 0)}
          {#if reading.wind_dir_degrees !== null && reading.wind_dir_degrees !== undefined}
            <span class="dir">from the {compass(reading.wind_dir_degrees)}</span>
          {/if}
        </dd>
      </div>
      <div><dt>Solar</dt><dd>{measure(reading.solar_wm2, 'W/m²', 0)}</dd></div>
      <div><dt>Rain today</dt><dd>{measure(reading.rain_day_in, 'in', 2)}</dd></div>
      {#if reading.snow_depth_in !== null && reading.snow_depth_in !== undefined}
        <div><dt>Snow depth</dt><dd>{measure(reading.snow_depth_in, 'in')}</dd></div>
      {/if}
    </dl>
  {:else if waitedLongEnough}
    <Notice tone="warning" title={copy.status.noReadingsYet}>
      <p>{copy.status.noReadingsDiagnostic}</p>
      {#if component?.last_error}
        <p class="err"><code>{component.last_error}</code></p>
      {/if}
      {#snippet actions()}
        <a class="btn btn-sm" href={`/stations/${key}/diagnostics`}>{copy.diagnostics.title}</a>
        <a class="btn btn-sm" href="/system/activity">{copy.status.checkActivity}</a>
      {/snippet}
    </Notice>
  {:else}
    <p class="waiting"><Spinner size={14} /> {copy.status.noReadingsYet}</p>
  {/if}
</Section>

{#if component}
  <Section title={copy.status.counters}>
    <ScheduleLine schedule={component.schedule} now={stream.now} />
    {#each component.notes as note (note)}
      <p class="note">{note}</p>
    {/each}
    <dl class="facts">
      <dt>Readings taken</dt>
      <dd class="tnum">{component.counters.runs_total}</dd>
      <dt>Failed readings</dt>
      <dd class="tnum">{component.counters.failed_total}</dd>
      <dt>{component.badge.label} since</dt>
      <dd>{stamp(component.since)}</dd>
      <dt>Settings in use</dt>
      <dd>{component.pending ? 'Saved, still catching up' : 'The saved ones'}</dd>
      {#if station?.shared_with.length}
        <dt>Shared with</dt>
        <dd>{station.shared_with.length} service{station.shared_with.length === 1 ? '' : 's'}</dd>
      {/if}
    </dl>
  </Section>
{/if}

{#if station?.kind === 'snowgauge'}
  <Section title={copy.status.device.heading}>
    {#snippet actions()}
      <button
        type="button"
        class="btn btn-sm"
        onclick={() => void readDevice()}
        disabled={deviceLoading}
      >
        {#if deviceLoading}<Spinner size={12} />{/if}
        {copy.status.device.reread}
      </button>
    {/snippet}
    <p class="note">{copy.status.device.intro}</p>
    {#if deviceError}
      <Notice tone="danger" title={deviceError} />
    {:else if device && !device.reachable}
      <Notice tone="danger" title={copy.status.device.unreachable}>
        {#if device.unreachable_because}<p>{device.unreachable_because}</p>{/if}
      </Notice>
    {:else if device}
      <dl class="facts">
        <dt>{copy.status.device.baseDistance}</dt>
        <dd>
          {#if device.base_distance_mm !== undefined}
            {device.base_distance_mm} mm
          {:else}
            {copy.status.device.notCalibrated}
          {/if}
        </dd>
        {#if device.snow_depth_mm !== undefined}
          <dt>{copy.status.device.depth}</dt>
          <dd>{device.snow_depth_mm} mm</dd>
        {/if}
        <!-- A gauge whose sensor stopped still answers, so reachable alone is not healthy. -->
        <dt>{copy.status.device.sensor}</dt>
        <dd>
          {#if device.sensor_ok}
            {copy.status.device.sensorOk}
          {:else}
            <span class="err"><StatusMark tone="danger" size={9} /> {device.sensor_detail ?? 'Not reporting'}</span>
          {/if}
        </dd>
        <dt>{copy.status.device.calibration}</dt>
        <dd>
          {device.calibration}{#if device.calibration_detail}<span class="muted"> · {device.calibration_detail}</span>{/if}
        </dd>
        {#if device.firmware_version}
          <dt>{copy.status.device.firmware}</dt>
          <dd>{device.firmware_version}</dd>
        {/if}
        {#if device.firmware_slot}
          <dt>{copy.status.device.slot}</dt>
          <dd>{device.firmware_slot}</dd>
        {/if}
        {#if device.rssi_dbm !== undefined}
          <dt>{copy.status.device.signal}</dt>
          <dd>{device.rssi_dbm} dBm</dd>
        {/if}
      </dl>
      {#if device.base_distance_mm === undefined}
        <p class="note">{copy.status.device.calibrateHint}</p>
      {/if}
    {/if}
  </Section>
{/if}

<style>
  .when {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .state {
    margin-bottom: var(--space-4);
  }
  .readings {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(10rem, 1fr));
    gap: var(--space-4) var(--space-5);
    margin: 0;
  }
  .readings dt {
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .readings dd {
    margin: 2px 0 0;
    font-size: var(--text-lg);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .readings .dir {
    display: block;
    font-size: var(--text-sm);
    font-weight: 400;
    color: var(--ink-2);
  }
  /* Dim rather than look current when the stream is down. */
  .readings.stale {
    opacity: 0.55;
  }
  .waiting {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--ink-2);
  }
  .note {
    font-size: var(--text-sm);
    color: var(--ink-2);
    margin-bottom: var(--space-3);
    max-width: 68ch;
  }
  .facts {
    margin-top: var(--space-3);
  }
  .tnum {
    font-variant-numeric: tabular-nums;
  }
  .err {
    color: var(--bad);
    display: inline-flex;
    align-items: center;
    gap: 6px;
    overflow-wrap: anywhere;
  }
</style>
