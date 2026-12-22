<script lang="ts">
  // One history chart, drawn by uPlot. Loaded only when the charts come near the screen.
  import uPlot from 'uplot';
  import 'uplot/dist/uPlot.min.css';
  import type { ChartSpec } from '../lib/charts';
  import { cardinal } from '../lib/wind/geometry';

  interface Props {
    spec: ChartSpec;
    data: (number | null)[][];
    /** "°F", "mph": each line's unit, in the order of `spec.lines`. */
    units: string[];
    timeZone?: string;
    /** Range in hours, to pick the time axis's labels. */
    hours: number;
  }

  let { spec, data, units, timeZone, hours }: Props = $props();
  let el: HTMLDivElement;
  let plot: uPlot | undefined;
  let readout = $state<string>();
  // Shorter on a phone, where the charts stack one above another.
  const height = (width: number) => (width < 480 ? 200 : 260);

  const css = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

  /** A #rrggbb colour at `a` opacity, for canvas fills. */
  function alpha(hex: string, a: number): string {
    const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex);
    return m ? `rgb(${parseInt(m[1]!, 16)} ${parseInt(m[2]!, 16)} ${parseInt(m[3]!, 16)} / ${a})` : hex;
  }

  function fmtValue(v: number | null | undefined, unit = units[0] ?? '', places = spec.places): string {
    if (v === null || v === undefined) return '–';
    return `${v.toFixed(places)}${unit === '°F' || unit === '°C' || unit === '%' ? '' : ' '}${unit}`;
  }

  const tz = (ts: number) => uPlot.tzDate(new Date(ts * 1000), timeZone ?? Intl.DateTimeFormat().resolvedOptions().timeZone);

  function timeLabel(ts: number): string {
    return new Intl.DateTimeFormat('en-US', {
      timeZone,
      weekday: 'short',
      month: 'short',
      day: 'numeric',
      hour: 'numeric',
      minute: '2-digit'
    }).format(ts * 1000);
  }

  /** Arrows along the middle, each pointing where the wind blows to, as long as it is fast. */
  function arrows(u: uPlot): void {
    const ctx = u.ctx;
    const xs = u.data[0]!;
    const dirs = u.data[1]!;
    const speeds = u.data[2]!;
    const maxSpeed = Math.max(1, ...(speeds as (number | null)[]).filter((s): s is number => s != null));
    const midY = u.bbox.top + u.bbox.height / 2;
    const room = Math.max(18, u.bbox.width / devicePixelRatio / 28);
    let lastX = -Infinity;
    ctx.save();
    ctx.strokeStyle = css('--chart-wind');
    ctx.fillStyle = css('--chart-wind');
    ctx.lineWidth = 1.5 * devicePixelRatio;
    for (let i = 0; i < xs.length; i++) {
      const d = dirs[i];
      const s = speeds[i];
      if (d == null) continue;
      const x = u.valToPos(xs[i]!, 'x', true);
      if (x - lastX < room * devicePixelRatio) continue;
      lastX = x;
      const len = (8 + 30 * ((s ?? 0) / maxSpeed)) * devicePixelRatio;
      // Compass "from" + 180° is where it blows to; canvas y runs down.
      const a = ((d + 180) * Math.PI) / 180;
      const dx = Math.sin(a) * len;
      const dy = -Math.cos(a) * len;
      ctx.beginPath();
      ctx.moveTo(x - dx / 2, midY - dy / 2);
      ctx.lineTo(x + dx / 2, midY + dy / 2);
      ctx.stroke();
      const hx = x + dx / 2;
      const hy = midY + dy / 2;
      const head = 4 * devicePixelRatio;
      ctx.beginPath();
      ctx.moveTo(hx, hy);
      ctx.lineTo(hx - head * Math.sin(a - 0.5), hy + head * Math.cos(a - 0.5));
      ctx.lineTo(hx - head * Math.sin(a + 0.5), hy + head * Math.cos(a + 0.5));
      ctx.closePath();
      ctx.fill();
    }
    ctx.restore();
  }

  function thresholds(u: uPlot): void {
    if (!spec.thresholds) return;
    const ctx = u.ctx;
    const [min, max] = [u.scales.y!.min!, u.scales.y!.max!];
    ctx.save();
    ctx.setLineDash([4 * devicePixelRatio, 4 * devicePixelRatio]);
    ctx.lineWidth = devicePixelRatio;
    ctx.font = `${12 * devicePixelRatio}px system-ui, sans-serif`;
    for (const t of spec.thresholds) {
      if (t.value < min || t.value > max) continue;
      const y = u.valToPos(t.value, 'y', true);
      ctx.strokeStyle = css(t.color);
      ctx.fillStyle = css(t.color);
      ctx.beginPath();
      ctx.moveTo(u.bbox.left, y);
      ctx.lineTo(u.bbox.left + u.bbox.width, y);
      ctx.stroke();
      ctx.textAlign = 'right';
      ctx.fillText(t.label, u.bbox.left + u.bbox.width - 4 * devicePixelRatio, y - 3 * devicePixelRatio);
    }
    ctx.restore();
  }

  function build(width: number) {
    const axisColor = css('--secondary');
    const grid = { stroke: css('--hairline'), width: 1 };
    const isArrows = spec.kind === 'arrows';
    const opts: uPlot.Options = {
      width,
      height: height(width),
      padding: [8, 4, 0, 0],
      tzDate: tz,
      legend: { show: false },
      cursor: {
        y: false,
        points: { size: 7, fill: css('--navy'), stroke: (u, i) => css(spec.lines[i - 1]?.color ?? '--content') },
        drag: { x: false, y: false }
      },
      scales: {
        x: { time: true },
        y: isArrows ? { range: [0, 1] } : spec.kind === 'bars' ? { range: (_u, _min, max) => [0, Math.max(max, 0.01) * 1.1] } : {}
      },
      axes: [
        {
          stroke: axisColor,
          grid,
          ticks: { show: false },
          font: '13px system-ui, sans-serif',
          values: hours <= 72 ? '{h}{aa}' : '{MMM} {D}',
          space: 70,
          size: 30
        },
        {
          show: !isArrows,
          stroke: axisColor,
          grid,
          ticks: { show: false },
          font: '13px system-ui, sans-serif',
          size: 56,
          space: 36,
          incrs: [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000]
        }
      ],
      series: [
        {},
        ...spec.lines.map((l, i) => ({
          label: l.label,
          stroke: css(l.color),
          width: i === 0 ? 2.5 : 2,
          dash: l.dash,
          show: !isArrows,
          spanGaps: false,
          points: { show: false },
          ...(spec.kind === 'bars'
            ? { paths: uPlot.paths.bars!({ size: [0.8, 12] }), fill: css(l.color), width: 0 }
            : {}),
          ...(i === 0 && spec.kind === 'line' && spec.lines.length === 1
            ? { fill: alpha(css(l.color), 0.14) }
            : {})
        }))
      ],
      hooks: {
        draw: [isArrows ? arrows : thresholds],
        setCursor: [
          (u) => {
            const i = u.cursor.idx;
            if (i == null) {
              readout = undefined;
              return;
            }
            const t = timeLabel(u.data[0]![i]!);
            if (isArrows) {
              const d = u.data[1]![i];
              const s = u.data[2]![i];
              readout = d == null ? `${t} · –` : `${t} · from ${cardinal(d)} (${Math.round(d)}°), ${fmtValue(s, units[1] ?? '', 1)}`;
            } else {
              readout = `${t} · ${spec.lines.map((l, k) => `${spec.lines.length > 1 ? l.label + ' ' : ''}${fmtValue(u.data[k + 1]![i], units[k] ?? '')}`).join(' · ')}`;
            }
          }
        ]
      }
    };
    plot?.destroy();
    plot = new uPlot(opts, data as uPlot.AlignedData, el);
  }

  $effect(() => {
    void data;
    build(el.clientWidth || 300);
    const ro = new ResizeObserver(() => plot?.setSize({ width: el.clientWidth, height: height(el.clientWidth) }));
    ro.observe(el);
    return () => {
      ro.disconnect();
      plot?.destroy();
      plot = undefined;
    };
  });

  const latest = $derived.by(() => {
    const ys = data[1] ?? [];
    for (let i = ys.length - 1; i >= 0; i--) if (ys[i] != null) return ys[i];
    return null;
  });
</script>

<figure class="chart">
  <figcaption>
    <span class="title">{spec.title}</span>
    <span class="value" aria-live="off">
      {#if readout}{readout}{:else if spec.kind !== 'arrows'}{fmtValue(latest)}{/if}
    </span>
  </figcaption>
  {#if spec.lines.length > 1 && spec.kind !== 'arrows'}
    <ul class="key">
      {#each spec.lines as l (l.metric)}
        <li><i style:background="var({l.color})" class={{ 'dashed': l.dash }}></i>{l.label}</li>
      {/each}
    </ul>
  {/if}
  <div class="plot" bind:this={el} role="img" aria-label="{spec.title}, {data[0]?.length ?? 0} points"></div>
</figure>

<style>
  .chart {
    border: 1px solid var(--card-border);
    border-radius: var(--radius);
    background: var(--card);
    padding: 14px 16px 8px;
    min-width: 0;
  }
  figcaption {
    display: flex;
    align-items: baseline;
    gap: 10px;
    min-height: 20px;
  }
  .title {
    font-size: 16px;
    font-weight: 600;
    white-space: nowrap;
  }
  .value {
    margin-left: auto;
    font-size: 14px;
    color: var(--secondary);
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .key {
    display: flex;
    gap: 12px;
    flex-wrap: wrap;
    font-size: 13px;
    color: var(--secondary);
    margin-top: 2px;
  }
  .key li {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .key i {
    width: 16px;
    height: 2px;
    border-radius: 1px;
  }
  .key i.dashed {
    mask: repeating-linear-gradient(90deg, #000 0 3px, transparent 3px 5px);
  }
  .plot {
    margin-top: 4px;
    min-height: 200px;
  }
  .plot :global(.u-cursor-x) {
    border-right: 1px solid var(--hairline);
  }
</style>
