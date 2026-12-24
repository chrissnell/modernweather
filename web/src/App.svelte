<script lang="ts">
  import { onMount } from 'svelte';
  import { Unit } from './gen/data_v2_values_pb';
  import Alerts from './components/Alerts.svelte';
  import Almanac from './components/Almanac.svelte';
  import Cells, { type Cell } from './components/Cells.svelte';
  import Charts from './components/Charts.svelte';
  import Forecast from './components/Forecast.svelte';
  import Header from './components/Header.svelte';
  import Nav from './components/Nav.svelte';
  import Now from './components/Now.svelte';
  import Radar from './components/Radar.svelte';
  import { air as airLevel, type AirMetric } from './lib/rules';
  import { station } from './lib/station.svelte';
  import { format } from './lib/units';
  import { num, value } from './lib/values';

  onMount(() => {
    const ctrl = new AbortController();
    void station.start(ctrl.signal);
    return () => ctrl.abort();
  });

  function cells(r: typeof station.primary, rows: [metric: string, label: string, air?: AirMetric][]): Cell[] {
    return rows.flatMap(([metric, label, a]) => {
      const { v, unit } = value(r, metric);
      if (v === undefined) return [];
      const status = a ? airLevel(a, v) : undefined;
      return [{ label, value: format(v, unit), status }];
    });
  }

  const rain = $derived(
    cells(station.primary, [
      ['rain_today', 'Today'],
      ['rain_rate', 'Rate'],
      ['rain_storm_total', 'Storm'],
      ['rain_24h', '24 hours'],
      ['rain_48h', '48 hours'],
      ['rain_72h', '72 hours']
    ])
  );

  // The snow station's numbers, or the weather station's when it measures snow itself.
  const snowReading = $derived(station.roles.snow !== undefined ? station.snow : station.primary);
  const snow = $derived.by((): Cell[] => {
    const r = snowReading;
    const depth = value(r, 'snow_depth_corrected').v !== undefined ? value(r, 'snow_depth_corrected') : value(r, 'snow_depth');
    if (depth.v === undefined) return [];
    const rate = num(r, 'snowfall_rate');
    const day = value(r, 'snow_24h');
    const accumulating = rate !== undefined && rate > 0 ? rate : day.v !== undefined && day.v > 0 ? day.v / 24 : 0;
    const rateUnit = r?.units['snowfall_rate'];
    return [
      { label: 'On the ground', value: format(depth.v, depth.unit, 1) },
      ...cells(r, [
        ['snow_24h', '24 hours'],
        ['snow_72h', '72 hours'],
        ['snow_storm_total', 'Storm'],
        ['snow_season_total', 'Season']
      ]),
      {
        label: 'Rate',
        value: rateUnit !== undefined ? format(accumulating, rateUnit, 1) : `${format(accumulating, depth.unit, 1)}/h`
      }
    ];
  });

  const airReading = $derived(station.roles.air !== undefined ? station.air : undefined);
  const air = $derived(
    cells(airReading, [
      ['pm25', 'PM2.5', 'pm25'],
      ['extra_float2', 'PM10', 'pm10'],
      ['extra_float1', 'PM1.0', 'pm1'],
      ['co2', 'CO₂', 'co2'],
      ['extra_float3', 'TVOC index', 'tvoc'],
      ['extra_float4', 'NOx index', 'nox']
    ])
  );

  // The daemon writes its version into the page's head; `pnpm dev` has none.
  const version = document.querySelector<HTMLMetaElement>('meta[name="mw-version"]')?.content;

  const radar = $derived(station.site?.radar?.enabled && station.site.location ? station.site : undefined);
  // The radar's scale bar follows the website's units.
  const metric = $derived(station.primary?.units['out_temp'] === Unit.DEG_C);
</script>

{#if station.failure}
  <main class="failure">
    <h1 class="section-title">This weather station is not answering</h1>
    <p class="secondary">{station.failure} The page will work again once the station’s server is back.</p>
    <button type="button" onclick={() => location.reload()}>Try again</button>
  </main>
{:else}
  <Header />
  <Nav />
  <main>
    <div class={['top', { 'with-readings': snow.length || rain.length || air.length }]}>
      <Now />
      {#if snow.length || rain.length || air.length}
        <div class="readings">
          {#if snow.length}<Cells title="Snow" id="snow" cells={snow} columns={2} />{/if}
          {#if rain.length}<Cells title="Rain" id="rain" cells={rain} columns={2} />{/if}
          {#if air.length}<Cells title="Air quality" id="air" cells={air} />{/if}
        </div>
      {/if}
    </div>
    <Alerts />
    <Forecast />
    {#if radar?.location}
      <div class="radar">
        <Radar
          lat={radar.location.latitude}
          lon={radar.location.longitude}
          token={radar.radar?.token ?? ''}
          timeZone={station.timeZone}
          {metric}
        />
      </div>
    {/if}
    <Charts />
    <Almanac />
  </main>
  <footer class="footer secondary">
    <a href="/privacy">Privacy</a>
    <a href="/support">Support</a>
    {#if version}<span class="version">Powered by <a href="https://github.com/chrissnell/modernweather">ModernWeather {version}</a></span>{/if}
  </footer>
{/if}

<style>
  main {
    display: grid;
    /* One wide child must not widen the whole page past a phone's screen. */
    grid-template-columns: minmax(0, 1fr);
    gap: clamp(36px, 4vw, 56px);
    padding: 4px var(--gutter) 40px;
    max-width: 1680px;
    margin: 0 auto;
  }
  .top {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 40px;
    align-items: start;
  }
  .top.with-readings {
    grid-template-columns: minmax(400px, 500px) minmax(0, 1fr);
    column-gap: clamp(40px, 4vw, 64px);
  }
  /* A thin line between the current conditions and the readings beside them. */
  .top.with-readings .readings {
    align-self: stretch;
    align-content: start;
    padding-left: clamp(40px, 4vw, 64px);
    border-left: 1px solid var(--hairline);
  }
  .readings {
    display: grid;
    /* Snow and Rain side by side, two columns by three rows; Air quality across the row below. */
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 28px 40px;
  }
  .readings > :global(#air) {
    grid-column: 1 / -1;
  }
  /* Alone on its row, the map is wide and short so the charts stay near. */
  .radar {
    --radar-aspect: 3 / 1;
  }
  .footer {
    display: flex;
    gap: 8px 20px;
    flex-wrap: wrap;
    padding: 16px var(--gutter) 32px;
    font-size: 12px;
    border-top: 1px solid var(--hairline);
    max-width: 1680px;
    margin: 0 auto;
  }
  .version {
    margin-left: auto;
  }
  .failure {
    max-width: 560px;
    padding-top: 20vh;
    gap: 12px;
  }
  .failure button {
    justify-self: start;
    border: 1px solid var(--card-border);
    background: var(--card);
    border-radius: 8px;
    padding: 8px 14px;
    cursor: pointer;
  }
  @media (max-width: 1100px) {
    .top.with-readings {
      grid-template-columns: minmax(0, 1fr);
      gap: 32px;
    }
    .top.with-readings .readings {
      padding-left: 0;
      border-left: 0;
      padding-top: 32px;
      border-top: 1px solid var(--hairline);
    }
  }
  @media (max-width: 640px) {
    .readings {
      grid-template-columns: minmax(0, 1fr);
    }
    .radar {
      --radar-aspect: 16 / 11;
    }
    main {
      padding-bottom: 88px;
    }
    .footer {
      padding-bottom: 96px;
    }
  }
</style>
