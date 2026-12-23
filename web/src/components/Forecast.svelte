<script lang="ts">
  import { timestampMs } from '@bufbuild/protobuf/wkt';
  import type { Forecast, ForecastPeriod } from '../gen/data_v2_pb';
  import { Unit } from '../gen/data_v2_values_pb';
  import { STOPS, axis, band, fromTop, smooth } from '../lib/band';
  import { forecastSummary, type DisplayUnits } from '../lib/outlook';
  import { precipKind } from '../lib/rules';
  import { station } from '../lib/station.svelte';
  import { clock, hour, hourOfDay, shortDate, shortWeekday, weekday } from '../lib/time';
  import { format, fromFahrenheit } from '../lib/units';
  import Segmented from './Segmented.svelte';

  type Range = 'tenDays' | 'next24Hours';
  let range = $state<Range>('tenDays');
  // Which edges still have periods past them, so the band can fade there.
  let more = $state({ before: false, after: false });
  function edges(el: HTMLElement) {
    more = { before: el.scrollLeft > 2, after: el.scrollLeft + el.clientWidth < el.scrollWidth - 2 };
  }
  function watchEdges(el: HTMLElement) {
    const update = () => edges(el);
    const ro = new ResizeObserver(update);
    ro.observe(el);
    if (el.firstElementChild) ro.observe(el.firstElementChild);
    el.addEventListener('scroll', update, { passive: true });
    update();
    return () => {
      ro.disconnect();
      el.removeEventListener('scroll', update);
    };
  }

  const tz = $derived(station.timeZone);
  const forecast = $derived<Forecast | undefined>(range === 'tenDays' ? station.daily : station.hourly);
  const periods = $derived<ForecastPeriod[]>(forecast?.periods.slice(0, range === 'tenDays' ? 10 : 24) ?? []);
  const units = $derived(forecast?.units ?? {});
  const n = $derived(periods.length);

  const BAND_H = 132;
  const W = 1000;
  const x = (i: number) => ((i + 0.5) / n) * W;

  const summary = $derived(
    forecast && n > 0
      ? forecastSummary(range, forecast.periods, units, tz ?? 'UTC', new Date(station.now), {
          temperature: units['high_temp'] ?? units['temp'] ?? Unit.DEG_F,
          rain: units['precipitation'] ?? Unit.IN,
          snow: units['snow'] ?? Unit.IN,
          speed: units['wind_speed'] ?? Unit.MPH,
          pressure: station.primary?.units['barometer'] ?? Unit.IN_HG
        } as DisplayUnits)
      : undefined
  );

  const tempUnit = $derived(range === 'tenDays' ? units['high_temp'] : units['temp']);
  const a = $derived(
    axis(range === 'tenDays' ? periods.flatMap((p) => [p.highTemp, p.lowTemp]) : periods.map((p) => p.temp))
  );
  const y = (v: number) => (a ? fromTop(a, v) * BAND_H : 0);
  const freezing = $derived(fromFahrenheit(32, tempUnit));
  const showFreezing = $derived(a !== undefined && freezing > a.lower && freezing < a.upper);

  const highs = $derived(periods.flatMap((p, i) => (p.highTemp === undefined ? [] : [[x(i), y(p.highTemp)] as [number, number]])));
  const lows = $derived(periods.flatMap((p, i) => (p.lowTemp === undefined ? [] : [[x(i), y(p.lowTemp)] as [number, number]])));
  const temps = $derived(periods.flatMap((p, i) => (p.temp === undefined ? [] : [[x(i), y(p.temp)] as [number, number]])));
  const shape = $derived(range === 'tenDays' ? band(highs, lows, W) : smooth(temps, W));

  // The colour scale as one gradient down the axis, so each part of the band shows its own
  // temperature's colour. Conversion is linear, so the stops keep their °F proportions.
  const coldF = STOPS[0]![0];
  const hotF = STOPS[STOPS.length - 1]![0];
  const gradient = $derived({ y1: y(fromFahrenheit(coldF, tempUnit)), y2: y(fromFahrenheit(hotF, tempUnit)) });

  function dayName(p: ForecastPeriod, i: number): string {
    if (i === 0) return 'Today';
    if (i === 1) return 'Tomorrow';
    const t = time(p);
    return i >= 7 ? `Next ${shortWeekday(t, tz)}` : weekday(t, tz);
  }

  /** For narrow columns; the date underneath tells this week's Mon from next week's. */
  function shortName(p: ForecastPeriod, i: number): string {
    if (i === 0) return 'Today';
    if (i === 1) return 'Tmrw';
    return shortWeekday(time(p), tz);
  }

  const time = (p: ForecastPeriod) => (p.time ? timestampMs(p.time) : 0);

  // Old stored forecasts carry the vendor's picture name ("snow.png") rather than a glyph.
  const iconGlyph = (icon: string | undefined) => (icon && /^[\uf000-\uf0ff]$/.test(icon) ? icon : '');

  interface Precip {
    dry: boolean;
    chance: number;
    amount?: string;
    glyph?: string;
  }

  function precip(p: ForecastPeriod): Precip {
    const kind = precipKind(p.weatherCode);
    const chance = Math.round(p.pop ?? 0);
    const value = kind === 'snow' ? p.snow : p.precipitation;
    const unit = kind === 'snow' ? units['snow'] : units['precipitation'];
    const dry = chance === 0 && !(value && value > 0);
    const shown = kind !== undefined || (value !== undefined && value > 0);
    return {
      dry,
      chance,
      // Snow to a tenth (3.0″), rain to a hundredth (0.02″), metric one place less.
      amount: shown ? format(value ?? 0, unit, (unit === Unit.IN ? 2 : unit === Unit.CM ? 1 : 0) - (kind === 'snow' && unit !== Unit.MM ? 1 : 0)) : undefined,
      glyph: kind === 'snow' ? '' : kind === 'rain' ? '' : undefined
    };
  }

  const updated = $derived(forecast?.updated ? timestampMs(forecast.updated) : undefined);
</script>

<section class="forecast" id="forecast" aria-labelledby="forecast-title">
  <div class="head">
    <h2 class="section-title" id="forecast-title">Forecast</h2>
    <Segmented
      label="Forecast range"
      options={[
        { value: 'tenDays', text: '10 days' },
        { value: 'next24Hours', text: '24 hours' }
      ]}
      value={range}
      onchange={(v) => (range = v)}
    />
    {#if updated && n > 0}<p class="updated secondary">Updated {clock(updated, tz)}</p>{/if}
  </div>
  {#if summary && n > 0}
    <div class="summary">
      <p class="headline">{summary.headline}</p>
      {#if summary.detail}<p class="detail">{summary.detail}</p>{/if}
    </div>
  {/if}

  {#if n === 0}
    <p class="empty secondary">
      {forecast ? 'No forecast is available for this station right now.' : 'Loading the forecast…'}
    </p>
  {:else}
    <div class={['scroller', { 'more-before': more.before, 'more-after': more.after }]} {@attach watchEdges}>
      <div class={['grid', { 'hours': range === 'next24Hours' }]} style:--n={n}>
        <ol class="row conditions" aria-label="Conditions">
          {#each periods as p, i (i)}
            <li class={{ 'today': range === 'tenDays' && i === 0 }}>
              <span class="icon" aria-hidden="true">{iconGlyph(p.icon)}</span>
              <span class={{ 'visually-hidden': range === 'next24Hours' }}>{p.weather ?? ''}</span>
            </li>
          {/each}
        </ol>

        <div class="band" style:height="{BAND_H}px" aria-hidden="true">
          {#if range === 'tenDays'}<div class="today-band" style:width="{100 / n}%"></div>{/if}
          <svg viewBox="0 0 {W} {BAND_H}" preserveAspectRatio="none">
            <defs>
              <linearGradient id="temp-scale" gradientUnits="userSpaceOnUse" x1="0" x2="0" y1={gradient.y1} y2={gradient.y2}>
                {#each STOPS as [f, color] (f)}
                  <stop offset={(f - coldF) / (hotF - coldF)} stop-color={color} />
                {/each}
              </linearGradient>
            </defs>
            {#if showFreezing}
              <line class="freezing" x1="0" x2={W} y1={y(freezing)} y2={y(freezing)} />
            {/if}
            {#if range === 'tenDays'}
              <path class="shape" d={shape} />
            {:else}
              <path class="line" d={shape} />
            {/if}
          </svg>
          {#if showFreezing}
            <span class="freezing-label" style:top="{y(freezing)}px">{format(freezing, tempUnit)}</span>
          {/if}
          {#each periods as p, i (i)}
            {#if range === 'tenDays'}
              {#if p.highTemp !== undefined}
                <span class="label high" style:left="{(x(i) / W) * 100}%" style:top="{y(p.highTemp)}px">{format(p.highTemp, tempUnit)}</span>
                <span class="dot" style:left="{(x(i) / W) * 100}%" style:top="{y(p.highTemp)}px"></span>
              {/if}
              {#if p.lowTemp !== undefined}
                <span class="label low" style:left="{(x(i) / W) * 100}%" style:top="{y(p.lowTemp)}px">{format(p.lowTemp, tempUnit)}</span>
                <span class="dot" style:left="{(x(i) / W) * 100}%" style:top="{y(p.lowTemp)}px"></span>
              {/if}
            {:else if p.temp !== undefined}
              <span class="label high" style:left="{(x(i) / W) * 100}%" style:top="{y(p.temp)}px">{format(p.temp, tempUnit)}</span>
              <span class="dot plain" style:left="{(x(i) / W) * 100}%" style:top="{y(p.temp)}px"></span>
            {/if}
          {/each}
        </div>

        <ol class="row names">
          {#each periods as p, i (i)}
            {#if range === 'tenDays'}
              <li class={{ 'today': i === 0 }}>
                <b class="slab long">{dayName(p, i)}</b>
                <b class="slab short" aria-hidden="true">{shortName(p, i)}</b>
                <span>{p.time ? shortDate(time(p), tz) : ''}</span>
                <span class="visually-hidden">
                  , high {format(p.highTemp, tempUnit)}, low {format(p.lowTemp, tempUnit)}, {p.weather}
                </span>
              </li>
            {:else}
              <li>
                <b>{hour(time(p), tz)}</b>
                {#if i === 0 || hourOfDay(time(p), tz) === 0}<span>{shortWeekday(time(p), tz)}</span>{/if}
                <span class="visually-hidden">, {format(p.temp, tempUnit)}, {p.weather}</span>
              </li>
            {/if}
          {/each}
        </ol>

        <ol class="row precip" aria-label="Precipitation">
          {#each periods as p, i (i)}
            {const pr = $derived(precip(p))}
            <li class={{ 'today': range === 'tenDays' && i === 0 }}>
              {#if pr.dry}
                <span class="visually-hidden">Dry</span>
              {:else}
                <span class="track"><i style:height="{Math.max(3, Math.round((pr.chance / 100) * 22))}px"></i></span>
                {#if pr.glyph}<span class="pglyph" aria-hidden="true">{pr.glyph}</span>{/if}
                {#if pr.amount}<strong>{pr.amount}</strong>{/if}
                <span class="secondary">{pr.chance}%</span>
              {/if}
            </li>
          {/each}
        </ol>
      </div>
    </div>
  {/if}
</section>

<style>
  .forecast {
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px 20px;
  }
  .summary {
    margin-top: 16px;
    padding: 14px 18px;
    border: 1px solid var(--card-border);
    border-radius: var(--radius);
    background: var(--card);
  }
  .headline {
    font: 700 18px/1.3 var(--slab);
  }
  .detail {
    margin-top: 4px;
    color: var(--body);
    max-width: 90ch;
  }
  .empty {
    padding: 40px 0;
  }
  .scroller {
    /* Positioned, so the hidden screen-reader labels inside stay inside: otherwise they
       hang off the page's own edge and widen it on a phone. */
    position: relative;
    overflow-x: auto;
    margin-top: 24px;
    scrollbar-width: thin;
    --fade: 36px;
  }
  /* A fade on any edge with more days past it: the scrollbar alone is hidden on phones and Macs. */
  .scroller.more-after {
    mask-image: linear-gradient(to right, #000 calc(100% - var(--fade)), transparent);
  }
  .scroller.more-before {
    mask-image: linear-gradient(to right, transparent, #000 var(--fade));
  }
  .scroller.more-before.more-after {
    mask-image: linear-gradient(to right, transparent, #000 var(--fade), #000 calc(100% - var(--fade)), transparent);
  }
  .grid {
    min-width: calc(var(--n) * 62px);
    container-type: inline-size;
  }
  .short {
    display: none;
  }
  /* Under about 92px a column, "Wednesday" no longer fits. */
  @container (max-width: 920px) {
    .long {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
    .short {
      display: block;
    }
  }
  .grid.hours {
    min-width: calc(var(--n) * 40px);
  }
  .row {
    display: grid;
    grid-template-columns: repeat(var(--n), minmax(0, 1fr));
    text-align: center;
  }
  .row li {
    padding: 2px 2px;
    min-width: 0;
  }
  .today {
    background: var(--today);
  }
  .conditions li {
    font-size: 11px;
    line-height: 1.2;
    color: var(--secondary);
    border-radius: 10px 10px 0 0;
    padding-top: 6px;
  }
  .icon {
    display: block;
    font: 22px/1.3 'Weather Icons';
    color: var(--content);
    margin-bottom: 2px;
  }
  .hours .icon {
    font-size: 17px;
  }
  .band {
    position: relative;
    margin: 10px 0 14px;
  }
  .today-band {
    position: absolute;
    inset: -10px auto -14px 0;
    background: var(--today);
  }
  .band svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
  }
  .shape {
    fill: url(#temp-scale);
    opacity: 0.9;
  }
  .line {
    fill: none;
    stroke: url(#temp-scale);
    stroke-width: 3;
    vector-effect: non-scaling-stroke;
    stroke-linecap: round;
  }
  .freezing {
    stroke: var(--freezing);
    stroke-dasharray: 4 5;
    vector-effect: non-scaling-stroke;
  }
  .freezing-label {
    position: absolute;
    right: 0;
    transform: translateY(-110%);
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.06em;
    color: var(--secondary);
  }
  .dot {
    position: absolute;
    width: 7px;
    height: 7px;
    margin: -3.5px 0 0 -3.5px;
    border-radius: 50%;
    background: var(--navy);
    box-shadow: 0 0 0 1.5px var(--papaya);
  }
  .dot.plain {
    width: 5px;
    height: 5px;
    margin: -2.5px 0 0 -2.5px;
    background: var(--papaya);
    box-shadow: none;
  }
  .label {
    position: absolute;
    transform: translate(-50%, calc(-100% - 6px));
    font: 600 13px var(--slab);
    white-space: nowrap;
  }
  .label.low {
    transform: translate(-50%, 6px);
  }
  .hours .label {
    font-size: 11px;
  }
  .names li {
    font-size: 11px;
    color: var(--secondary);
    line-height: 1.25;
    display: flex;
    flex-direction: column;
  }
  .names b {
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--content);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .hours .names b {
    font: 600 11px var(--sans);
    text-transform: none;
    letter-spacing: 0;
  }
  .precip {
    border-top: 1px solid var(--hairline);
  }
  .precip li {
    display: flex;
    flex-direction: column;
    align-items: center;
    font-size: 11px;
    padding-top: 4px;
    padding-bottom: 4px;
    border-radius: 0 0 10px 10px;
  }
  .track {
    height: 22px;
    display: flex;
    align-items: flex-end;
    width: 100%;
    justify-content: center;
  }
  .track i {
    width: min(46%, 30px);
    background: var(--wind);
    border-radius: 3px 3px 0 0;
  }
  .precip strong {
    font-size: 13px;
    font-weight: 600;
    white-space: nowrap;
  }
  .hours .precip strong {
    font-size: 11px;
  }
  .pglyph {
    font: 14px/1.4 'Weather Icons';
    color: var(--wind);
  }
  .updated {
    margin-left: auto;
    font-size: 12px;
  }
</style>
