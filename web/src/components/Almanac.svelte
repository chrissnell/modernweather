<script lang="ts">
  import { timestampMs } from '@bufbuild/protobuf/wkt';
  import type { Almanac } from '../gen/data_v2_pb';
  import { api } from '../lib/api';
  import { station } from '../lib/station.svelte';
  import { clock, longDate } from '../lib/time';
  import { format } from '../lib/units';
  import { cardinal } from '../lib/wind/geometry';

  // Every record the old page listed, in its order. The server sends only the ones the
  // station has, so a missing sensor drops its rows.
  const RECORDS: readonly [key: string, label: string][] = [
    ['high_temp', 'Highest temperature'],
    ['low_temp', 'Lowest temperature'],
    ['high_wind_speed', 'Strongest wind'],
    ['max_rain_hour', 'Most rain in an hour'],
    ['max_rain_day', 'Most rain in a day'],
    ['low_barometer', 'Lowest barometer'],
    ['high_solar', 'Strongest sun'],
    ['low_humidity', 'Lowest humidity'],
    ['deepest_snow', 'Deepest snow'],
    ['max_snow_hour', 'Most snow in an hour'],
    ['max_snow_day', 'Most snow in a day'],
    ['high_pm25', 'Highest PM2.5'],
    ['high_pm10_in', 'Highest PM10'],
    ['high_co2', 'Highest CO₂'],
    ['high_tvoc', 'Highest TVOC index'],
    ['high_aqi_pm25', 'Highest AQI (PM2.5)'],
    ['high_aqi_pm10', 'Highest AQI (PM10)']
  ];

  const REFRESH_MS = 5 * 60_000;
  const PLACES: Record<string, number> = { high_temp: 1, low_temp: 1, high_wind_speed: 1, high_pm25: 1, high_pm10_in: 1 };

  // An air-quality station of its own keeps its own records.
  let airAlmanac = $state<Almanac>();
  $effect(() => {
    const { weather, air } = station.roles;
    if (air === undefined || air === weather) return;
    // Fetched again as often as the weather station's, so a new record or a failed first try
    // does not wait for a reload.
    const ctrl = new AbortController();
    const load = () => {
      if (document.hidden) return;
      api.getAlmanac({ station: air }, { signal: ctrl.signal }).then(
        (a) => (airAlmanac = a),
        () => {}
      );
    };
    load();
    const t = setInterval(load, REFRESH_MS);
    return () => {
      clearInterval(t);
      ctrl.abort();
    };
  });

  const tz = $derived(station.timeZone);
  const rows = $derived(
    RECORDS.flatMap(([key, label]) => {
      const source = station.almanac?.records[key] ? station.almanac : airAlmanac?.records[key] ? airAlmanac : undefined;
      const r = source?.records[key];
      if (!source || !r) return [];
      const unit = source.units[key];
      const at = r.time ? timestampMs(r.time) : undefined;
      return [
        {
          key,
          label,
          value: format(r.value, unit, PLACES[key]),
          from: r.windDir !== undefined ? `from ${cardinal(r.windDir)}` : undefined,
          when: at === undefined ? undefined : `${longDate(at, tz)}, ${clock(at, tz)}`
        }
      ];
    })
  );
</script>

<section class="almanac" id="almanac" aria-labelledby="almanac-title">
  <h2 class="section-title" id="almanac-title">All-time records</h2>
  {#if rows.length === 0}
    <p class="note secondary">{station.almanac ? 'No records yet.' : 'Loading records…'}</p>
  {:else}
    <dl>
      {#each rows as r (r.key)}
        <div class="row">
          <dt>{r.label}</dt>
          <dd>
            <span class="value">{r.value}{#if r.from}<span class="from">{r.from}</span>{/if}</span>
            {#if r.when}<span class="when secondary">{r.when}</span>{/if}
          </dd>
        </div>
      {/each}
    </dl>
  {/if}
</section>

<style>
  .almanac {
    padding-top: 14px;
    border-top: 1px solid var(--hairline);
  }
  dl {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 280px), 1fr));
    column-gap: 32px;
    margin-top: 8px;
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 12px;
    padding: 8px 0;
    border-bottom: 1px solid var(--hairline);
  }
  dt {
    font-size: 13px;
    color: var(--secondary);
  }
  dd {
    display: grid;
    justify-items: end;
    text-align: right;
  }
  .value {
    font: 500 17px var(--slab);
    white-space: nowrap;
  }
  .from {
    margin-left: 0.35em;
    font: 13px var(--sans);
    color: var(--secondary);
  }
  .when {
    font-size: 11px;
  }
  .note {
    padding: 16px 0;
  }
</style>
