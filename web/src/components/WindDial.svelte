<script lang="ts">
  // The app's wind dial, drawn from the same geometry: a 270° speed arc with gusts in a
  // lighter tint, the last hour's 16-petal rose inside a compass circle, a red marker
  // pointing in from where the wind comes, and the speed in the centre.
  import * as G from '../lib/wind/geometry';

  interface Props {
    speed: number | undefined;
    gust: number | undefined;
    /** Where the wind comes from; undefined hides the marker (calm or unknown). */
    direction: number | undefined;
    rose: number[] | undefined;
    scaleMax: number;
    /** "MPH", drawn under the number. */
    unit: string;
    /** "miles per hour", for the spoken description. */
    unitName: string;
    size?: number;
  }

  let { speed, gust, direction, rose, scaleMax, unit, unitName, size = 170 }: Props = $props();

  const L = G.TRACK_LENGTH;
  // The app's petal opacities, raised when the reader asks for more contrast.
  const petalRange: [number, number] =
    typeof matchMedia === 'function' && matchMedia('(prefers-contrast: more)').matches ? [0.55, 1] : [0.35, 1];
  const speedF = $derived(speed === undefined ? 0 : G.fraction(speed, scaleMax));
  const gustF = $derived(speed === undefined ? 0 : Math.max(gust === undefined ? speedF : G.fraction(gust, scaleMax), speedF));
  const track = $derived(G.trackPath(0, scaleMax, scaleMax));
  const marker = $derived(
    direction === undefined || !Number.isFinite(direction)
      ? undefined
      : G.markerPoints(direction).map((p) => `${p.x.toFixed(2)},${p.y.toFixed(2)}`).join(' ')
  );
  const petals = $derived(
    rose?.length === G.BIN_COUNT
      ? rose.flatMap((share, i) => {
          const d = G.petalPath(i, share);
          return d ? [{ d, opacity: G.petalOpacity(share, petalRange) }] : [];
        })
      : []
  );
  const label = $derived(G.describe(speed, gust, direction, rose, unitName));
  const ticks = [0, 90, 180, 270].map((a) => [G.point(a, G.TICK_INNER_RADIUS), G.point(a, G.COMPASS_RADIUS)] as const);
</script>

<svg
  class="dial"
  width={size}
  height={size}
  viewBox="0 0 {G.DESIGN} {G.DESIGN}"
  role="img"
  aria-label={label}
>
  <path class="track" d={track} />
  <circle class="compass" cx={G.CENTER.x} cy={G.CENTER.y} r={G.COMPASS_RADIUS} />
  {#each ticks as [a, b], i (i)}
    <line class="tick" x1={a.x} y1={a.y} x2={b.x} y2={b.y} />
  {/each}
  {#each petals as p, i (i)}
    <path class="petal" d={p.d} style:--o={p.opacity} />
  {/each}
  {#if gustF > 0}<path class="arc gust" d={track} stroke-dasharray="{gustF * L} {L}" />{/if}
  {#if speedF > 0}<path class="arc" d={track} stroke-dasharray="{speedF * L} {L}" />{/if}
  {#if marker}<polygon class="marker" points={marker} />{/if}
  <text class="speed" x={G.CENTER.x} y={G.CENTER.y + 6}>{speed === undefined ? '–' : Math.round(speed)}</text>
  <text class="unit" x={G.CENTER.x} y={G.CENTER.y + 17}>{unit}</text>
  <text class="scale" x={G.ZERO_LABEL.x} y={G.ZERO_LABEL.y}>0</text>
  <text class="scale" x={G.MAX_LABEL.x} y={G.MAX_LABEL.y}>{Math.round(scaleMax)}</text>
</svg>

<style>
  .dial {
    display: block;
    overflow: visible;
  }
  path,
  circle,
  line {
    fill: none;
  }
  .track {
    stroke: var(--dial-track);
    stroke-width: 6;
    stroke-linecap: round;
  }
  .arc {
    stroke: var(--wind);
    stroke-width: 6;
    stroke-linecap: round;
    transition: stroke-dasharray 0.5s var(--ease-out);
  }
  .arc.gust {
    stroke-opacity: var(--gust-opacity);
  }
  .compass {
    stroke: var(--dial-compass);
    stroke-width: 1;
  }
  .tick {
    stroke: var(--dial-tick);
    stroke-width: 1.5;
  }
  .petal {
    fill: var(--wind);
    fill-opacity: var(--o);
  }
  .marker {
    fill: var(--live);
    transition: transform 0.5s var(--ease-out);
  }
  text {
    text-anchor: middle;
    fill: var(--content);
  }
  .speed {
    font: 500 22px var(--slab);
  }
  .unit {
    font: 600 8.5px var(--sans);
    letter-spacing: 0.06em;
    fill: var(--secondary);
  }
  .scale {
    font: 9px var(--sans);
    fill: var(--secondary);
  }
</style>
