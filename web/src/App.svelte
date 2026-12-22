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
    <div class="top">
      <Now />
      <Forecast />
    </div>
    <Alerts />
    {#if snow.length || rain.length || air.length || radar}
      <div class={['mid', { 'with-radar': radar }]}>
        <div class="readings">
          {#if snow.length}<Cells title="Snow" id="snow" cells={snow} />{/if}
          {#if rain.length}<Cells title="Rain" id="rain" cells={rain} />{/if}
          {#if air.length}<Cells title="Air quality" id="air" cells={air} columns={snow.length && rain.length ? 6 : 3} />{/if}
        </div>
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
    gap: 22px;
    padding: 4px var(--gutter) 40px;
    max-width: 1680px;
    margin: 0 auto;
  }
  .top {
    display: grid;
    grid-template-columns: minmax(360px, 440px) minmax(0, 1fr);
    gap: 40px;
    align-items: start;
  }
  .mid {
    display: grid;
    gap: 22px 40px;
    align-items: start;
  }
  /* Beside the radar the groups pair up, so their height comes near the map's. */
  .mid.with-radar {
    grid-template-columns: minmax(0, 1fr) minmax(320px, 36%);
  }
  .readings {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 260px), 1fr));
    gap: 22px 36px;
  }
  .with-radar .readings {
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 340px), 1fr));
  }
  /* Under a pair of groups, air quality takes the whole row rather than leave a hole. */
  .readings > :global(#air.wide) {
    grid-column: 1 / -1;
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
  @media (max-width: 900px) {
    .mid.with-radar {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  @media (max-width: 1100px) {
    .top {
      grid-template-columns: minmax(0, 1fr);
      gap: 28px;
    }
  }
  @media (max-width: 640px) {
    main {
      padding-bottom: 88px;
    }
    .footer {
      padding-bottom: 96px;
    }
  }
</style>
