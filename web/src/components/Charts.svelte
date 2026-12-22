<script lang="ts">
  import type { History } from '../gen/data_v2_pb';
  import { api } from '../lib/api';
  import { CHARTS, METRICS, RANGES, chartData, type Range, type Source } from '../lib/charts';
  import { station } from '../lib/station.svelte';
  import { label } from '../lib/units';
  import Segmented from './Segmented.svelte';

  const HOURS: Record<Range, number> = { '24h': 24, '72h': 72, '7d': 168, '30d': 720, '1y': 8760 };
  const REFRESH_MS = 5 * 60_000;

  let range = $state<Range>('24h');
  let near = $state(false);
  let Chart = $state<typeof import('./Chart.svelte').default>();
  let histories = $state<Partial<Record<Source, History>>>({});
  let loading = $state(false);
  let failed = $state(false);
  let section: HTMLElement;

  // Charts and uPlot load once the section is within a screen of being seen.
  $effect(() => {
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          near = true;
          io.disconnect();
        }
      },
      { rootMargin: '800px 0px' }
    );
    io.observe(section);
    return () => io.disconnect();
  });

  $effect(() => {
    if (near && !Chart) void import('./Chart.svelte').then((m) => (Chart = m.default));
  });

  $effect(() => {
    if (!near || !station.site) return;
    const r = range;
    const ctrl = new AbortController();
    let last = 0;
    const load = () => {
      last = Date.now();
      void fetchAll(r, ctrl.signal);
    };
    load();
    const t = setInterval(() => {
      if (!document.hidden) load();
    }, REFRESH_MS);
    // A tab back after hours or days catches up at once rather than at the next tick.
    const visible = () => {
      if (!document.hidden && Date.now() - last >= REFRESH_MS) load();
    };
    document.addEventListener('visibilitychange', visible);
    return () => {
      clearInterval(t);
      document.removeEventListener('visibilitychange', visible);
      ctrl.abort();
    };
  });

  async function fetchAll(r: Range, signal: AbortSignal) {
    const { weather, snow, air } = station.roles;
    const step = RANGES.find((x) => x.value === r)!.step;
    // With no snow station of its own, the weather station's depth is charted.
    const asks: [Source, bigint | undefined, string[]][] = [
      ['weather', weather, snow === undefined ? [...METRICS.weather, ...METRICS.snow] : METRICS.weather],
      ['snow', snow, METRICS.snow],
      ['air', air, METRICS.air]
    ];
    loading = true;
    failed = false;
    const results = await Promise.allSettled(
      asks.map(([, id, metrics]) => (id === undefined ? Promise.resolve(undefined) : api.getHistory({ station: id, range: step(), metrics }, { signal })))
    );
    if (signal.aborted) return;
    const next: Partial<Record<Source, History>> = {};
    asks.forEach(([source], i) => {
      const res = results[i]!;
      if (res.status === 'fulfilled' && res.value) next[source] = res.value;
    });
    if (snowFromWeather()) next.snow = next.weather;
    failed = results.every((x) => x.status === 'rejected');
    histories = next;
    loading = false;
  }

  const snowFromWeather = () => station.roles.snow === undefined;

  const charts = $derived(
    CHARTS.flatMap((spec) => {
      const h = histories[spec.source];
      const data = chartData(spec, h);
      return data ? [{ spec, data, units: spec.lines.map((l) => label(h?.units[l.metric])) }] : [];
    })
  );
</script>

<section class="charts" id="charts" aria-labelledby="charts-title" bind:this={section}>
  <div class="head">
    <h2 class="section-title" id="charts-title">Charts</h2>
    <Segmented label="Chart range" options={RANGES} value={range} onchange={(v) => (range = v)} />
    <a class="jump" href="#almanac">
      All-time records
      <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true"><path d="M12 5v14M6 13l6 6 6-6" /></svg>
    </a>
  </div>

  {#if failed}
    <p class="note secondary">The charts could not be loaded. They will try again in a few minutes.</p>
  {:else if charts.length === 0}
    <p class="note secondary">{loading || !near ? 'Loading charts…' : 'No history to chart for this range yet.'}</p>
  {:else if Chart}
    <div class={['grid', { 'loading': loading }]} aria-busy={loading}>
      {#each charts as c (c.spec.key)}
        <Chart spec={c.spec} data={c.data} units={c.units} timeZone={station.timeZone} hours={HOURS[range]} />
      {/each}
    </div>
  {/if}
</section>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 12px 20px;
    flex-wrap: wrap;
    padding-top: 14px;
    border-top: 1px solid var(--hairline);
  }
  .jump {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    font-weight: 600;
    text-decoration: none;
  }
  .jump:hover {
    text-decoration: underline;
  }
  .jump svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 560px), 1fr));
    gap: 20px 24px;
    margin-top: 16px;
    transition: opacity 0.3s var(--ease-out);
  }
  .grid.loading {
    opacity: 0.6;
  }
  .note {
    padding: 24px 0;
  }
</style>
