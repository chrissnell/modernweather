// Live weather radar: the MapLibre glue. Loaded with `import()` so MapLibre and its
// stylesheet stay out of the first bundle.

import { Map as MapLibre, Marker, NavigationControl, ScaleControl, setWorkerUrl } from 'maplibre-gl';
// MapLibre finds its worker beside its own module, which bundling moves; the build ships the
// worker (self-contained) as its own hashed file and MapLibre is told where.
import workerUrl from 'maplibre-gl/dist/maplibre-gl-worker.mjs?url';
import type { AddLayerObject, MapOptions } from 'maplibre-gl';
import 'maplibre-gl/dist/maplibre-gl.css';

setWorkerUrl(workerUrl);
import {
  MANIFEST_URL,
  STYLE_URL,
  buildRadarFillColor,
  frameTilesUrl,
  indexAfterRefresh,
  needsToken,
  newestFrames,
  parseManifestFrames,
  withToken,
  zoomForWidthMiles,
  type Frame,
} from './palette';

const FRAME_MS = 500; // per-frame dwell
const HOLD_MS = 1500; // longer hold on the newest frame
const POLL_MS = 60_000; // manifest refresh
const DESKTOP_MAX_FRAMES = 36;
const MOBILE_MAX_FRAMES = 12;
const OPACITY = 0.75;

export interface RadarOptions {
  lat: number;
  lon: number;
  token: string;
  /** Width of the map's view, in miles. */
  widthMiles?: number;
  /** Scale bar in kilometres instead of miles. */
  metric?: boolean;
  /** Start playing once frames arrive. Defaults to off on touch devices and under reduced motion. */
  autoplay?: boolean;
}

export type RadarStatus = 'loading' | 'ready' | 'empty' | 'error';

export interface RadarState {
  status: RadarStatus;
  /** Oldest first. */
  frames: Frame[];
  /** Index of the frame on screen, -1 when there is none. */
  index: number;
  playing: boolean;
}

export interface RadarControls {
  play(): void;
  pause(): void;
  /** Stop and jump to the newest frame. */
  reset(): void;
  seek(i: number): void;
  setMetric(metric: boolean): void;
  destroy(): void;
}

const media = (q: string) => typeof matchMedia === 'function' && matchMedia(q).matches;

export function mountRadar(el: HTMLElement, opts: RadarOptions, onState: (s: RadarState) => void): RadarControls {
  const widthMiles = opts.widthMiles ?? 200;
  const isTouch = media('(pointer: coarse)');
  const autoplay = opts.autoplay ?? (!isTouch && !media('(prefers-reduced-motion: reduce)'));
  const maxFrames = isTouch ? MOBILE_MAX_FRAMES : DESKTOP_MAX_FRAMES;
  const sign = (url: string) => withToken(url, opts.token);
  const zoom = () => zoomForWidthMiles(widthMiles, opts.lat, el.clientWidth || 800);

  let status: RadarStatus = 'loading';
  let frames: Frame[] = [];
  let index = -1;
  let curTs: number | null = null;
  let playing = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let pollTimer: ReturnType<typeof setInterval> | undefined;
  let resizeTimer: ReturnType<typeof setTimeout> | undefined;
  let destroyed = false;
  const mounted = new Set<number>();
  const fillColor = buildRadarFillColor();

  const emit = () => {
    if (!destroyed) onState({ status, frames, index, playing });
  };

  const mapOptions: MapOptions = {
    container: el,
    style: STYLE_URL,
    center: [opts.lon, opts.lat],
    zoom: zoom(),
    attributionControl: { compact: true },
    cooperativeGestures: isTouch,
    transformRequest: (url: string) => ({ url: needsToken(url) ? sign(url) : url }),
  };

  let map: MapLibre;
  try {
    map = new MapLibre(mapOptions);
  } catch (e) {
    // No WebGL, most often.
    console.warn('[radar]', e);
    status = 'error';
    queueMicrotask(emit);
    return { play() {}, pause() {}, reset() {}, seek() {}, setMetric() {}, destroy() { destroyed = true; } };
  }

  const scale = new ScaleControl({ unit: opts.metric ? 'metric' : 'imperial' });
  map.addControl(new NavigationControl({ showCompass: false }), 'top-right');
  map.addControl(scale, 'bottom-left');

  // Keep the chosen width across resizes and orientation changes.
  const resizer = new ResizeObserver(() => {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => map.setZoom(zoom()), 200);
  });
  resizer.observe(el);

  const sourceId = (ts: number) => `radar-${ts}`;
  const layerId = (ts: number) => `radar-fill-${ts}`;
  const firstSymbolId = () => map.getStyle().layers.find((l) => l.type === 'symbol')?.id;

  function ensureFrame(ts: number, visible: boolean) {
    if (!map.getSource(sourceId(ts))) {
      map.addSource(sourceId(ts), {
        type: 'vector',
        minzoom: 3,
        maxzoom: 8,
        tiles: [sign(frameTilesUrl(ts))],
        attribution: 'NEXRAD via NWS / Iowa State Mesonet',
      });
    }
    if (!map.getLayer(layerId(ts))) {
      const layer = {
        id: layerId(ts),
        type: 'fill',
        source: sourceId(ts),
        'source-layer': 'radar',
        paint: { 'fill-color': fillColor, 'fill-antialias': false, 'fill-opacity': visible ? OPACITY : 0 },
      } as AddLayerObject;
      map.addLayer(layer, firstSymbolId());
    }
    mounted.add(ts);
  }

  function removeFrame(ts: number) {
    if (map.getLayer(layerId(ts))) map.removeLayer(layerId(ts));
    if (map.getSource(sourceId(ts))) map.removeSource(sourceId(ts));
    mounted.delete(ts);
  }

  function showFrame(ts: number) {
    if (ts === curTs) return;
    const prev = curTs;
    curTs = ts;
    ensureFrame(ts, true);
    if (prev !== null && map.getLayer(layerId(prev))) map.setPaintProperty(layerId(prev), 'fill-opacity', 0);
    if (map.getLayer(layerId(ts))) map.setPaintProperty(layerId(ts), 'fill-opacity', OPACITY);
  }

  function showIndex(i: number) {
    index = i;
    const f = frames[i];
    if (f) showFrame(f.ts);
    emit();
  }

  function scheduleNext() {
    clearTimeout(timer);
    if (!playing || frames.length <= 1) return;
    const atNewest = index >= frames.length - 1;
    timer = setTimeout(() => {
      showIndex((index + 1) % frames.length);
      scheduleNext();
    }, atNewest ? HOLD_MS : FRAME_MS);
  }

  function play() {
    if (frames.length <= 1) return;
    playing = true;
    scheduleNext();
    emit();
  }

  function pause() {
    playing = false;
    clearTimeout(timer);
    emit();
  }

  function seek(i: number) {
    playing = false;
    clearTimeout(timer);
    if (!frames.length) return emit();
    showIndex(Math.max(0, Math.min(Math.round(i), frames.length - 1)));
  }

  async function poll() {
    try {
      const res = await fetch(sign(MANIFEST_URL), { cache: 'no-store' });
      if (!res.ok) throw new Error(`manifest: HTTP ${res.status}`);
      const next = newestFrames(parseManifestFrames(await res.json()), maxFrames);
      if (destroyed) return;
      if (!next.length) {
        // Keep showing what we have; only an empty first answer is "no radar".
        if (!frames.length) {
          status = 'empty';
          emit();
        }
        return;
      }
      const keep = new Set(next.map((f) => f.ts));
      for (const ts of [...mounted]) if (!keep.has(ts) && ts !== curTs) removeFrame(ts);
      for (const f of next) ensureFrame(f.ts, false);
      frames = next;
      status = 'ready';
      showIndex(indexAfterRefresh(frames, curTs));
      if (playing) scheduleNext();
    } catch (e) {
      console.warn('[radar] manifest poll failed', e);
      if (!destroyed && !frames.length) {
        status = 'error';
        emit();
      }
    }
  }

  map.on('load', () => {
    new Marker().setLngLat([opts.lon, opts.lat]).addTo(map);
    void poll().then(() => {
      if (autoplay && !destroyed) play();
    });
    pollTimer = setInterval(() => void poll(), POLL_MS);
  });

  // Single-tile fetch errors are benign; only a failure before the map loads
  // (the style, say) leaves nothing to show.
  map.on('error', (e) => {
    console.warn('[radar]', e.error?.message ?? e);
    const fromSource = 'sourceId' in e && typeof e.sourceId === 'string';
    if (!map.loaded() && !fromSource && status === 'loading') {
      status = 'error';
      emit();
    }
  });

  emit();

  return {
    play,
    pause,
    reset: () => seek(frames.length - 1),
    seek,
    setMetric: (metric) => scale.setUnit(metric ? 'metric' : 'imperial'),
    destroy() {
      destroyed = true;
      clearTimeout(timer);
      clearTimeout(resizeTimer);
      clearInterval(pollTimer);
      resizer.disconnect();
      map.remove();
    },
  };
}
