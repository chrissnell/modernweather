// Live weather radar: the pure half. Reuses the Graywolf maps service
// (https://maps.nw5w.com): Americana basemap + per-frame NEXRAD vector contours.
//
// The band values, the ptype codes and every hex below are copied verbatim from
// graywolf's `web/src/lib/map/sources/radar-source.js`, which is where the
// contour generator's own palette lives. Both ends have to agree about what a
// color means, so a change belongs there first and is mirrored here.

/** A MapLibre expression, loosely typed: the style-spec types are not a direct dependency. */
export type Expr = (string | number | Expr)[];

// Liquid precipitation, keyed by each band's dBZ lower bound. This is the
// classic NWS green/yellow/red progression, not RainViewer's "Universal Blue":
// Universal Blue spends its six weakest bands on cyan and blue, which is the
// exact 10-30 dBZ window winter precipitation lives in, and snow is blue on
// every radar product a reader recognizes. Blue cannot mean both, so liquid
// gave it up (see PTYPE_COLORS).
export const DBZ_BANDS = [5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75] as const;
export const DBZ_COLORS: Readonly<Record<number, string>> = {
  5: '#cdfccd', 10: '#9bf79b', 15: '#5fe85f', 20: '#22cc22', 25: '#11a011',
  30: '#0a7a0a', 35: '#ffee00', 40: '#ffaa00', 45: '#ff4400', 50: '#e60000',
  55: '#c10000', 60: '#9a0000', 65: '#f800fd', 70: '#9854c6', 75: '#ffffff',
};

// Surface precipitation type, carried on every contour's `ptype` attribute.
// Cross-repo contract with the generator (`radar-contour/src/ptype.rs`): never
// renumber, the codes are baked into every tile already in the archive. 0 means
// the generator had no type information and renders on the liquid ramp.
export const PTYPE_NONE = 0;
export const PTYPE_RAIN = 1;
export const PTYPE_SNOW = 2;
export const PTYPE_SLEET = 3;
export const PTYPE_FREEZING_RAIN = 4;
export const PTYPE_MIXED = 5;

export type Ptype =
  | typeof PTYPE_NONE
  | typeof PTYPE_RAIN
  | typeof PTYPE_SNOW
  | typeof PTYPE_SLEET
  | typeof PTYPE_FREEZING_RAIN
  | typeof PTYPE_MIXED;

// Frozen and mixed precipitation. Hues follow NWS hazard convention -- snow
// blue, sleet pink, freezing rain violet, mixed neutral.
//
// The ramps stop at 40 dBZ on purpose: frozen precipitation is a weak scatterer,
// and a `step` with no stop above 40 holds the darkest color for anything
// stronger instead of running off the end of the ramp.
//
// Each type also owns a lightness range, not just a hue. Red-green dichromats
// keep lightness and lose hue, and two pairs collapse under that loss: the two
// blues (snow, freezing rain) and the two near-neutrals (sleet, mixed). Each
// pair is split in lightness -- snow light / freezing rain dark, sleet light /
// mixed dark -- so lightness encodes type as well as intensity. Intensity still
// reads monotonically *within* a type, which is the comparison a reader
// actually makes. `palette.test.ts` pins this with simulated dichromacy.
export const PTYPE_BANDS = [5, 10, 15, 20, 25, 30, 35, 40] as const;
export const PTYPE_COLORS: Readonly<Record<number, Readonly<Record<number, string>>>> = {
  [PTYPE_SNOW]: {
    5: '#e4f0fe', 10: '#cde3fe', 15: '#b1d5fd', 20: '#97c6fc',
    25: '#7ab6fc', 30: '#5ea7fb', 35: '#3f96fa', 40: '#2085f9',
  },
  [PTYPE_SLEET]: {
    5: '#fedcec', 10: '#fec9e1', 15: '#fdb4d6', 20: '#fc9dc9',
    25: '#fc84bc', 30: '#fb6bae', 35: '#fa4d9e', 40: '#f9117d',
  },
  [PTYPE_FREEZING_RAIN]: {
    5: '#b179fc', 10: '#a767fb', 15: '#9c54fb', 20: '#9040fa',
    25: '#8226f9', 30: '#6e06f5', 35: '#6006d7', 40: '#5305ba',
  },
  [PTYPE_MIXED]: {
    5: '#988881', 10: '#8d7c74', 15: '#81716a', 20: '#74665f',
    25: '#675a54', 30: '#5c504b', 35: '#4f4540', 40: '#433a36',
  },
};

export const PTYPE_LABELS: Readonly<Record<Ptype, string>> = {
  [PTYPE_NONE]: 'Precipitation',
  [PTYPE_RAIN]: 'Rain',
  [PTYPE_SNOW]: 'Snow',
  [PTYPE_SLEET]: 'Sleet',
  [PTYPE_FREEZING_RAIN]: 'Freezing rain',
  [PTYPE_MIXED]: 'Mixed',
};

function colorAt(colors: Readonly<Record<number, string>>, dbz: number): string {
  const c = colors[dbz];
  if (c === undefined) throw new Error(`radar palette has no color for ${dbz} dBZ`);
  return c;
}

// MapLibre `step` expression over a polygon's `dbz`. A polygon in the lowest
// band falls below the first stop and takes the base output, so stops begin at
// the second band.
function buildStep(bands: readonly number[], colors: Readonly<Record<number, string>>): Expr {
  const expr: Expr = ['step', ['get', 'dbz'], colorAt(colors, bands[0] ?? 0)];
  for (const dbz of bands.slice(1)) expr.push(dbz, colorAt(colors, dbz));
  return expr;
}

/** The liquid intensity ramp. Also what `ptype` 0 and 1 resolve to. */
export function buildDbzFillColor(): Expr {
  return buildStep(DBZ_BANDS, DBZ_COLORS);
}

/** The intensity ramp for one frozen/mixed type; liquid for anything else. */
export function buildPtypeFillColor(ptype: number): Expr {
  const colors = PTYPE_COLORS[ptype];
  return colors ? buildStep(PTYPE_BANDS, colors) : buildDbzFillColor();
}

// Switch palette on precipitation type, then ramp on intensity within it. Rain
// and "no type information" share the default branch, so a tile generated
// before `ptype` existed renders exactly as it always did.
//
// `['get', 'ptype']` must stay unwrapped: a `to-number`/`number` cast throws on
// a missing attribute, and MapLibre would paint every pre-`ptype` tile black.
export function buildRadarFillColor(): Expr {
  return [
    'match',
    ['get', 'ptype'],
    PTYPE_SNOW, buildPtypeFillColor(PTYPE_SNOW),
    PTYPE_SLEET, buildPtypeFillColor(PTYPE_SLEET),
    PTYPE_FREEZING_RAIN, buildPtypeFillColor(PTYPE_FREEZING_RAIN),
    PTYPE_MIXED, buildPtypeFillColor(PTYPE_MIXED),
    buildDbzFillColor(),
  ];
}

export interface LegendSwatch {
  dbz: number;
  color: string;
}

export interface LegendRow {
  ptype: Ptype;
  label: string;
  swatches: LegendSwatch[];
}

// Legend model, light -> heavy, derived from the palette so the key cannot
// drift from what the map paints. Color encodes two dimensions (type x
// intensity), so the key is load-bearing rather than polish. The liquid row is
// labelled "Rain" because that is what a reader calls it; untyped echo renders
// on the same ramp.
export function buildLegendRows(): LegendRow[] {
  const row = (ptype: Ptype, bands: readonly number[], colors: Readonly<Record<number, string>>): LegendRow => ({
    ptype,
    label: PTYPE_LABELS[ptype],
    swatches: bands.map((dbz) => ({ dbz, color: colorAt(colors, dbz) })),
  });
  const winter = (p: Ptype) => row(p, PTYPE_BANDS, PTYPE_COLORS[p] ?? {});
  return [
    row(PTYPE_RAIN, DBZ_BANDS, DBZ_COLORS),
    winter(PTYPE_SNOW),
    winter(PTYPE_SLEET),
    winter(PTYPE_FREEZING_RAIN),
    winter(PTYPE_MIXED),
  ];
}

/**
 * Zoom so a `widthPx`-wide map spans `miles` at latitude `latDeg`, clamped to [3, 11].
 * Web-Mercator: meters/px = 156543.03 * cos(lat) / 2^z.
 */
export function zoomForWidthMiles(miles: number, latDeg: number, widthPx: number): number {
  const meters = miles * 1609.344;
  const lat = (latDeg * Math.PI) / 180;
  const z = Math.log2((156543.03 * Math.cos(lat) * widthPx) / meters);
  return Math.max(3, Math.min(z, 11));
}

export interface Frame {
  /** Unix seconds. */
  ts: number;
  iso: string;
}

/** Radar manifest -> oldest-first frames. The manifest's `frames` is newest-first. */
export function parseManifestFrames(json: unknown): Frame[] {
  if (!json || typeof json !== 'object') return [];
  const m = json as { schema_version?: unknown; frames?: unknown };
  if (m.schema_version !== 1 || !Array.isArray(m.frames)) return [];
  const frames: Frame[] = [];
  for (const f of m.frames as unknown[]) {
    if (!f || typeof f !== 'object') continue;
    const { ts, iso } = f as { ts?: unknown; iso?: unknown };
    if (typeof ts !== 'number' || typeof iso !== 'string') continue;
    frames.push({ ts, iso });
  }
  frames.reverse();
  return frames;
}

/** The newest `max` frames of an oldest-first list. */
export function newestFrames(frames: Frame[], max: number): Frame[] {
  return frames.length > max ? frames.slice(frames.length - max) : frames;
}

/**
 * Where playback should sit after the frame list is replaced: on the frame it was
 * showing if that survived, otherwise on the newest. -1 for an empty list.
 */
export function indexAfterRefresh(frames: Frame[], currentTs: number | null): number {
  if (currentTs !== null) {
    const at = frames.findIndex((f) => f.ts === currentTs);
    if (at >= 0) return at;
  }
  return frames.length - 1;
}

export const TILE_HOST = 'maps.nw5w.com';
export const STYLE_URL = `https://${TILE_HOST}/style/americana-roboto/style.json`;
export const MANIFEST_URL = `https://${TILE_HOST}/radar/manifest.json`;

export function frameTilesUrl(ts: number): string {
  return `https://${TILE_HOST}/radar/${ts}/{z}/{x}/{y}.pbf`;
}

/** Append the maps-service token as `t=`. */
export function withToken(url: string, token: string): string {
  const sep = url.includes('?') ? '&' : '?';
  return `${url}${sep}t=${encodeURIComponent(token)}`;
}

/** Every request to the maps service carries the token, except the public style files. */
export function needsToken(url: string): boolean {
  const base = `https://${TILE_HOST}/`;
  return url.startsWith(base) && !url.startsWith(`${base}style/`);
}
