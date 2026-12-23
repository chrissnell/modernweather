<script lang="ts">
  import { onMount } from 'svelte';
  import { buildLegendRows } from '../lib/radar/palette';
  import type { RadarControls, RadarState } from '../lib/radar/map';
  import { clock } from '../lib/time';

  interface Props {
    lat: number;
    lon: number;
    token: string;
    metric?: boolean;
    /** The station's IANA time zone, for the frame time. */
    timeZone?: string;
  }

  let { lat, lon, token, metric = false, timeZone }: Props = $props();

  const legend = buildLegendRows();

  let section: HTMLElement;
  let mapEl: HTMLDivElement;
  let controls: RadarControls | undefined;
  /** Undefined until the panel scrolls near the viewport. */
  let radar = $state<RadarState>();

  const frame = $derived(radar && radar.index >= 0 ? radar.frames[radar.index] : undefined);
  const time = $derived(frame ? clock(frame.ts * 1000, timeZone) : '–');
  const ready = $derived(radar?.status === 'ready');
  const canPlay = $derived(ready && (radar?.frames.length ?? 0) > 1);
  const message = $derived.by(() => {
    switch (radar?.status) {
      case 'loading':
        return 'Loading radar…';
      case 'empty':
        return 'No radar images are available right now.';
      case 'error':
        return 'Radar is not available right now.';
      default:
        return '';
    }
  });

  const failed = (): RadarState => ({ status: 'error', frames: [], index: -1, playing: false });

  onMount(() => {
    let cancelled = false;

    async function start() {
      radar = { status: 'loading', frames: [], index: -1, playing: false };
      try {
        const { mountRadar } = await import('../lib/radar/map');
        if (cancelled) return;
        controls = mountRadar(mapEl, { lat, lon, token, metric, widthMiles: 200 }, (s) => (radar = s));
      } catch (e) {
        console.warn('[radar]', e);
        if (!cancelled) radar = failed();
      }
    }

    let io: IntersectionObserver | undefined;
    if (typeof IntersectionObserver === 'undefined') {
      void start();
    } else {
      io = new IntersectionObserver(
        (entries) => {
          if (entries.some((e) => e.isIntersecting)) {
            io?.disconnect();
            void start();
          }
        },
        { rootMargin: '200px' },
      );
      io.observe(section);
    }

    return () => {
      cancelled = true;
      io?.disconnect();
      controls?.destroy();
      controls = undefined;
    };
  });

  $effect(() => {
    controls?.setMetric(metric);
  });

  function toggle() {
    if (radar?.playing) controls?.pause();
    else controls?.play();
  }
</script>

<section class="radar" bind:this={section} aria-labelledby="radar-title">
  <h2 class="section-title" id="radar-title">Radar</h2>

  <div class="frame">
    <div class="map" bind:this={mapEl} role="region" aria-label="Radar map"></div>
    {#if message}
      <p class="message" role="status">{message}</p>
    {/if}
  </div>

  <div class="controls">
    <button
      type="button"
      class="icon"
      onclick={toggle}
      disabled={!canPlay}
      aria-label={radar?.playing ? 'Pause radar loop' : 'Play radar loop'}
      title={radar?.playing ? 'Pause' : 'Play'}
    >
      <svg viewBox="0 0 16 16" aria-hidden="true">
        {#if radar?.playing}
          <rect x="3.5" y="2.5" width="3" height="11" rx="0.75" />
          <rect x="9.5" y="2.5" width="3" height="11" rx="0.75" />
        {:else}
          <path d="M4.5 2.6v10.8a.6.6 0 0 0 .9.5l8.6-5.4a.6.6 0 0 0 0-1L5.4 2.1a.6.6 0 0 0-.9.5z" />
        {/if}
      </svg>
    </button>
    <button
      type="button"
      class="icon"
      onclick={() => controls?.reset()}
      disabled={!ready}
      aria-label="Show the latest radar image"
      title="Latest"
    >
      <svg viewBox="0 0 16 16" aria-hidden="true">
        <path d="M2.5 2.6v10.8a.6.6 0 0 0 .9.5l7.6-5.4a.6.6 0 0 0 0-1L3.4 2.1a.6.6 0 0 0-.9.5z" />
        <rect x="11.5" y="2.5" width="2.5" height="11" rx="0.75" />
      </svg>
    </button>
    <input
      type="range"
      min="0"
      max={Math.max(0, (radar?.frames.length ?? 1) - 1)}
      step="1"
      value={Math.max(0, radar?.index ?? 0)}
      disabled={!canPlay}
      aria-label="Radar image time"
      aria-valuetext={time}
      oninput={(e) => controls?.seek(Number(e.currentTarget.value))}
    />
    <time class="when" datetime={frame?.iso}>{time}</time>
  </div>

  <details class="legend">
    <summary>
      Legend
      <svg class="chevron" viewBox="0 0 12 12" aria-hidden="true"><path d="M3 4.5l3 3 3-3" /></svg>
    </summary>
    <div class="grid">
      {#each legend as row (row.ptype)}
        <span class="label">{row.label}</span>
        <span
          class="ramp"
          role="img"
          aria-label={`${row.label}: light to heavy, ${row.swatches[0]?.dbz} to ${row.swatches.at(-1)?.dbz} dBZ and above`}
        >
          {#each row.swatches as s (s.dbz)}
            <i style:background-color={s.color} title={`${s.dbz} dBZ`}></i>
          {/each}
        </span>
      {/each}
      <span class="axis"><span>Light</span><span>Heavy</span></span>
    </div>
  </details>
</section>

<style>
  .radar {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }

  .frame {
    position: relative;
    flex: 1 1 auto;
    min-height: 240px;
    aspect-ratio: var(--radar-aspect, 16 / 11);
    max-height: 70vh;
    border: 1px solid var(--card-border);
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--card);
  }

  .map {
    position: absolute;
    inset: 0;
  }

  .message {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    margin: 0;
    padding: 16px;
    text-align: center;
    font-size: 13px;
    color: var(--secondary);
    background: var(--navy);
  }

  .controls {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .icon {
    flex: none;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    padding: 0;
    border: 1px solid var(--card-border);
    border-radius: 8px;
    background: var(--card);
    color: var(--content);
    cursor: pointer;
    transition: background-color 0.2s var(--ease-out);
  }

  .icon svg {
    width: 16px;
    height: 16px;
    fill: currentColor;
  }

  .icon:hover:not(:disabled) {
    background: var(--highlight);
  }

  .icon:focus-visible,
  input:focus-visible,
  summary:focus-visible {
    outline: 2px solid var(--wind);
    outline-offset: 2px;
  }

  .icon:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  input[type='range'] {
    flex: 1 1 auto;
    min-width: 0;
    margin: 0;
    accent-color: var(--wind);
    cursor: pointer;
  }

  input[type='range']:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .when {
    flex: none;
    min-width: 4.5em;
    text-align: right;
    font-family: var(--slab);
    font-size: 13px;
    color: var(--content);
  }

  .legend {
    font-size: 12px;
    color: var(--secondary);
  }

  summary {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    cursor: pointer;
    list-style: none;
    border-radius: 4px;
  }

  summary::-webkit-details-marker {
    display: none;
  }

  .chevron {
    width: 12px;
    height: 12px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
    transition: transform 0.2s var(--ease-out);
  }

  .legend[open] .chevron {
    transform: rotate(180deg);
  }

  /* Labels and ramps share one grid, so the five scales line up on the widest label. */
  .grid {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 5px 10px;
    align-items: center;
    margin-top: 8px;
  }

  .label {
    white-space: nowrap;
  }

  /* One flex child per band, so a ramp with fewer bands still spans the column. */
  .ramp {
    display: flex;
    height: 10px;
    border: 1px solid var(--card-border);
    border-radius: 3px;
    overflow: hidden;
  }

  .ramp i {
    flex: 1 1 0;
  }

  .axis {
    grid-column: 2;
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }

  @media (pointer: coarse) {
    .icon {
      width: 44px;
      height: 44px;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .icon,
    .chevron {
      transition: none;
    }
  }
</style>
