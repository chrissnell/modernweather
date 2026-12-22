<script lang="ts">
  import { timestampMs } from '@bufbuild/protobuf/wkt';
  import { station } from '../lib/station.svelte';
  import { sky, windCaption } from '../lib/rules';
  import { clock } from '../lib/time';
  import { dialLabel, format, spokenSpeed, toUS } from '../lib/units';
  import { num, value } from '../lib/values';
  import { cardinal } from '../lib/wind/geometry';
  import Cells, { type Cell } from './Cells.svelte';
  import WindDial from './WindDial.svelte';

  const r = $derived(station.primary);
  const temp = $derived(value(r, 'out_temp'));
  const feels = $derived(value(r, 'feels_like'));
  const condition = $derived(sky(num(r, 'solar_watts'), num(r, 'potential_solar_watts')));

  const today = $derived(station.daily?.periods[0]);
  const tempUnit = $derived(station.daily?.units['high_temp'] ?? station.daily?.units['temp']);

  const wind = $derived(value(r, 'wind_speed'));
  const gust = $derived(num(r, 'wind_gust'));
  const dir = $derived(num(r, 'wind_dir'));
  // Calm is judged in mph whatever the display unit, as the app does.
  const calm = $derived(
    wind.v !== undefined && toUS(wind.v, wind.unit) < 1 && (gust === undefined || toUS(gust, wind.unit) < 1)
  );
  const caption = $derived(
    windCaption(wind.v, gust, dir === undefined || calm ? undefined : cardinal(dir), calm, dialLabel(wind.unit), dir)
  );

  const tz = $derived(station.timeZone);
  const almanac = $derived(station.almanac);
  const sunrise = $derived(almanac?.sunrise ? timestampMs(almanac.sunrise) : undefined);
  const sunset = $derived(almanac?.sunset ? timestampMs(almanac.sunset) : undefined);

  const LUNAR_MONTH = 29.530588853;
  /** One of the 28 Weather Icons moon glyphs, U+F095 (new) onwards, as the app picks it. */
  function moonGlyph(ageDays: number): string {
    const cycle = Number.isFinite(ageDays) ? ageDays % LUNAR_MONTH : 0;
    return String.fromCodePoint(0xf095 + (Math.round((Math.max(cycle, 0) / LUNAR_MONTH) * 28) % 28));
  }

  const cells = $derived.by((): Cell[] => {
    const v = (m: string) => value(r, m);
    const out: Cell[] = [];
    if (v('out_humidity').v !== undefined) out.push({ label: 'Humidity', value: format(v('out_humidity').v, v('out_humidity').unit) });
    if (v('dew_point').v !== undefined) out.push({ label: 'Dew point', value: format(v('dew_point').v, v('dew_point').unit) });
    if (v('barometer').v !== undefined) out.push({ label: 'Barometer', value: format(v('barometer').v, v('barometer').unit) });
    if (v('solar_watts').v !== undefined) out.push({ label: 'Solar', value: format(v('solar_watts').v, v('solar_watts').unit) });
    if (sunrise !== undefined || sunset !== undefined)
      out.push({ label: 'Sunrise · sunset', value: `${clock(sunrise, tz)} · ${clock(sunset, tz)}` });
    return out;
  });
</script>

<section class="now" id="now" aria-label="Now">
  <div class="hero">
    <div class="reading">
      <p class="temp slab" aria-label="Temperature {format(temp.v, temp.unit)}">{format(temp.v, temp.unit)}</p>
      {#if condition}<p class="condition">{condition}</p>{/if}
      {#if feels.v !== undefined}<p class="secondary">Feels like {format(feels.v, feels.unit)}</p>{/if}
      {#if today?.highTemp !== undefined || today?.lowTemp !== undefined}
        <p class="secondary">Today {format(today?.highTemp, tempUnit)} / {format(today?.lowTemp, tempUnit)}</p>
      {/if}
    </div>
    <figure class="wind">
      <WindDial
        speed={wind.v}
        {gust}
        direction={calm ? undefined : dir}
        rose={station.rose}
        scaleMax={station.windScale}
        unit={dialLabel(wind.unit)}
        unitName={spokenSpeed(wind.unit)}
      />
      <figcaption>{caption}</figcaption>
    </figure>
  </div>

  <Cells title="Conditions" id="conditions" {cells}>
    {#snippet extra()}
      {#if almanac?.moonPhase}
        <div class="moon">
          <span class="glyph" aria-hidden="true" style:rotate="{almanac.moonCrescentAngle || 0}deg"
            >{moonGlyph(almanac.moonAgeDays)}</span
          >
          <span>
            <span class="secondary">Moon</span>
            {almanac.moonPhase}, {Math.round(almanac.moonIllumination * 100)}% lit,
            {Math.round(almanac.moonAgeDays)} {Math.round(almanac.moonAgeDays) === 1 ? 'day' : 'days'} old
          </span>
        </div>
      {/if}
    {/snippet}
  </Cells>
</section>

<style>
  .now {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 22px;
    align-content: start;
  }
  .hero {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 20px;
  }
  .temp {
    font-size: clamp(84px, 9vw, 112px);
    font-weight: 800;
    line-height: 0.85;
    letter-spacing: -0.03em;
    margin-bottom: 10px;
  }
  .condition {
    font-size: 18px;
    font-weight: 600;
  }
  .wind {
    display: grid;
    justify-items: center;
    gap: 2px;
  }
  figcaption {
    font-size: 13px;
    font-weight: 600;
  }
  .moon {
    display: flex;
    align-items: center;
    gap: 10px;
    padding-top: 8px;
    font-size: 15px;
  }
  .moon .secondary {
    font-size: 12px;
    margin-right: 4px;
  }
  /* On the narrowest phones the dial gives up a little room so a "-12°" still fits beside it. */
  @media (max-width: 380px) {
    .hero {
      gap: 6px;
    }
    .wind :global(.dial) {
      width: 140px;
      height: 140px;
    }
  }
  .glyph {
    font: 22px/1 'Weather Icons';
    color: var(--content);
    display: inline-block;
    width: 22px;
    text-align: center;
  }
</style>
